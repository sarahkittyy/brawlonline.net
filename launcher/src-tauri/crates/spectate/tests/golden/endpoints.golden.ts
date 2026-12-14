/* eslint-disable no-console, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires */
/**
 * The spectate module's endpoints as the page calls them: setup.ts itself (`setupSpectateIpc`) with Electron, the
 * accounts manager, the Dolphin manager and the settings manager stood in for, against a plain HTTP server over a
 * named pipe (fetchOver; Node's own fetch is replaced by it, as setup.ts gives the client none). Each step invokes a
 * channel, pushes to the watch stream, changes what the stand-ins answer or calls the settings listener; after it (and
 * once nothing more happens) the answer as the bridge sends it (or the rejection's text), the events sent to the
 * windows, the calls of the stand-ins, the requests as they arrived and the log's lines. For crates/spectate
 * (tests/endpoints.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/spectate/tests/golden/endpoints.golden.ts > src-tauri/crates/spectate/tests/golden/endpoints.json
 *
 * The folder is written "<dir>", the time in a commandId "<t>". The status timer runs on the clock: its readings are
 * not recorded, only what they lead to.
 */
import electronLog from "electron-log";
import fs from "fs";
import Module from "module";
import net from "net";
import os from "os";
import path from "path";

import { decode as decodeFromBridge, encode as encodeForBridge } from "../../../../../src/tauri/codec";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

const SCRATCH = process.env.PPO_SPECTATE_SCRATCH ?? "E:\\brawl-online-testing\\tauri-launcher\\spectate";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "endpoints-"));

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const events: unknown[] = [];
const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow: {
        getAllWindows: () => [
          {
            webContents: {
              send: (channel: string, payload: unknown) => events.push([channel, encodeForBridge(payload)]),
            },
          },
        ],
      },
    };
  }
  return originalLoad.call(this, request, ...rest);
};

/**
 * Node's own fetch with its connections made to `pipe` (a named pipe, a Unix socket elsewhere), whatever address the
 * URL has: this computer's TCP loopback fails at times while other work fills it, and a pipe does not.
 */
async function fetchOver(pipe: string): Promise<typeof fetch> {
  await fetch("data:,");
  const globalDispatcher = (globalThis as unknown as Record<symbol, object>)[Symbol.for("undici.globalDispatcher.1")];
  const Dispatcher = globalDispatcher.constructor as new (options: unknown) => unknown;
  const dispatcher = new Dispatcher({ connect: { socketPath: pipe } });
  const nodeFetch = globalThis.fetch;
  return (input, init) => nodeFetch(input, { ...init, dispatcher } as RequestInit);
}
const PIPE =
  process.platform === "win32"
    ? `\\\\.\\pipe\\golden-spectate-endpoints-${process.pid}`
    : path.join(os.tmpdir(), `golden-spectate-endpoints-${process.pid}.sock`);

const uidOf = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [ME, BOB] = ["a", "b"].map(uidOf);
const STREAM = "3fa9c0d1e2b4";
const OTHER = "bbbbbbbbbbbb";
const UID = "00112233445566778899aabbccddeeff";

type Json = unknown;
function entry(id: string, startedAt: string, patch: Record<string, Json> = {}) {
  return {
    id,
    mode: "direct",
    room: null,
    isTeams: false,
    startedAt,
    spectators: 2,
    game: { number: 1, place: 1, startedAt, stageId: 3, state: "playing" },
    players: [
      { uid: "p1", displayName: "ann", connectCode: "ANN#1", characterId: 2, costume: 0, teamId: null, wins: 0 },
      { uid: "p2", displayName: "bob", connectCode: "BOB#2", characterId: 9, costume: 0, teamId: null, wins: 0 },
    ],
    ...patch,
  };
}
const FIRST = entry(STREAM, "2026-10-14T01:00:00Z", { build: "mymod" });
const SECOND = entry(OTHER, "2026-10-14T01:05:00Z");
const PLAYING = entry("cccccccccccc", "2026-10-14T01:06:00Z", {
  players: [{ uid: ME, displayName: "me", connectCode: "ME#1", characterId: 2, costume: 0, teamId: null, wins: 0 }],
});
const chatLine = (id: number, who: string, displayName: string, text: string) => ({
  id,
  uid: who,
  displayName,
  connectCode: `${displayName.slice(0, 3).toUpperCase()}#1`,
  text,
  at: "2026-11-15T20:00:00.000Z",
});
/** A chunk as the replay writer stores it, not deflated (ReplayFile EncodeChunk). */
function chunk(type: string, raw: Buffer): string {
  const { crc32 } = require("../../../../../src/replays/replay_format");
  const h = Buffer.alloc(20);
  h.write(type, 0, "latin1");
  h.writeUInt32LE(0, 4);
  h.writeUInt32LE(raw.length, 8);
  h.writeUInt32LE(raw.length, 12);
  h.writeUInt32LE(crc32(raw), 16);
  return Buffer.concat([h, raw]).toString("base64");
}
const sse = (...evs: Json[]) => evs.map((ev) => `data: ${JSON.stringify(ev)}\n\n`).join("");

type World = {
  token: string | null;
  open: boolean;
  /** What playbackStatus answers; "<last>" in it is the newest request's commandId. */
  status: Json;
  closeOnEnd: boolean;
  disableChat: boolean;
  /** spectateDir() throws this. */
  dirFails: string | null;
  /** spectateDir() is a file. */
  dirIsFile: boolean;
  /** launchPlaybackDolphin rejects with this (else the playback Dolphin is open from then on). */
  playFail: string | null;
  /** netplayOnlineDir() is a folder under a file: the ignore list cannot be written (its mkdir fails). */
  onlineUnderFile: boolean;
};
type Step =
  /** `payload` as the bridge sends it (decoded for the handler); null: the page sent nothing. */
  (
    | { op: "invoke"; channel: string; payload: Record<string, Json> | null }
    /** The invoke goes on while the next steps run; `finish` has its answer. */
    | { op: "begin"; channel: string; payload: Record<string, Json> }
    | { op: "finish" }
    | { op: "push"; text: string }
    | { op: "set"; world: Partial<World> }
    /** The settings manager says Disable Chat changed. */
    | { op: "setting"; key: string }
    | { op: "files" }
  ) & {
    /** The stand-ins' calls of two chains that both wait for the disk: each chain's calls are in their order. */
    race?: string;
  };

const invoke = (channel: string, payload: Record<string, Json> | null = {}): Step => ({
  op: "invoke",
  channel,
  payload,
});
const set = (world: Partial<World>): Step => ({ op: "set", world });
const push = (...evs: Json[]): Step => ({ op: "push", text: sse(...evs) });

const STEPS: Step[] = [
  invoke("spectate_getState"),
  set({ token: null }),
  invoke("spectate_list", { uid: ME }),
  set({ token: "token-of-the-session" }),
  invoke("spectate_list", { uid: ME }),
  invoke("spectate_setAutoPlayGames", { games: ["pplus", "mymod"] }),
  invoke("spectate_setAutoPlayGames", { games: "ab" }),
  invoke("spectate_setAutoPlayGames", { games: 5 }),
  invoke("spectate_setAutoPlayGames", {}),
  invoke("spectate_setAutoPlayGames", { games: [] }),
  invoke("spectate_setAutoPlay", { on: true }),
  invoke("spectate_setAutoPlay", { on: false }),
  invoke("spectate_setAutoPlay", {}),
  invoke("spectate_setAutoPlay", { on: false }),
  invoke("spectate_watch", { uid: ME, stream: "nope" }),
  invoke("spectate_watch", { uid: ME }),
  invoke("spectate_watch", { uid: ME, stream: "dddddddddddd" }),
  invoke("spectate_watch", { uid: ME, stream: "cccccccccccc" }),
  set({ dirIsFile: true }),
  invoke("spectate_watch", { uid: ME, stream: STREAM }),
  set({ dirIsFile: false, dirFails: "no playback install" }),
  invoke("spectate_watch", { uid: ME, stream: STREAM }),
  set({ dirFails: null }),
  invoke("spectate_getState"),
  // A watch from its welcome to the stream's end, with the chat.
  { op: "begin", channel: "spectate_watch", payload: { uid: ME, stream: STREAM } },
  push({
    type: "welcome",
    stream: FIRST,
    you: ME,
    chat: [chatLine(1, BOB, "bob", "hello"), chatLine(2, ME, "me", "hi")],
    spectators: [{ uid: BOB, displayName: "bob", connectCode: "BOB#1" }],
  }),
  { op: "finish" },
  push(
    { type: "game", game: 1, number: 1, uid: UID },
    { type: "chunk", game: 1, i: 0, b: chunk("INFO", Buffer.from("{}")) },
  ),
  push({ type: "chunk", game: 1, i: 1, b: chunk("FRMS", Buffer.alloc(16, 7)) }),
  push({ type: "spectators", count: 3, names: [{ uid: BOB, displayName: "bob" }] }),
  push({ type: "chat", line: chatLine(3, BOB, "bob", "gg") }),
  set({
    status: {
      commandId: "<last>",
      state: "playing",
      chat: {
        run: "run-1",
        out: [
          { seq: 1, stream: STREAM, hide: BOB, hidden: true },
          { seq: 2, stream: STREAM, send: "nice" },
          { seq: 3, stream: STREAM, list: "first" },
        ],
      },
    },
  }),
  { op: "files" },
  // Dolphin asks to ignore someone while the ignore list cannot be written: social's writeHidden rejects with Node's
  // error, which the chat logs.
  set({
    onlineUnderFile: true,
    status: {
      commandId: "<last>",
      state: "playing",
      chat: {
        run: "run-1",
        out: [
          { seq: 1, stream: STREAM, hide: BOB, hidden: true },
          { seq: 2, stream: STREAM, send: "nice" },
          { seq: 3, stream: STREAM, list: "first" },
          { seq: 4, stream: STREAM, hide: ME, hidden: true },
        ],
      },
    },
  }),
  set({ onlineUnderFile: false }),
  set({ disableChat: true }),
  { op: "setting", key: "disableChat" },
  set({ disableChat: false, closeOnEnd: false }),
  invoke("spectate_setAutoPlay", { on: false }),
  {
    ...push({ type: "end", game: 1 }, { type: "over" }),
    // The game's file is closed before the last request to playback, and the chat file waits for the ignore list to be
    // read: two chains that each wait for the disk, so which call comes first is the disk's doing.
    race: "the chat file and the last playback request",
  },
  set({ status: { commandId: "<last>", state: "close" } }),
  invoke("spectate_getState"),
  set({ status: null }),
  { op: "files" },
  // A game without a build, whose playback Dolphin cannot open.
  set({ playFail: "Dolphin could not start." }),
  { op: "begin", channel: "spectate_watch", payload: { uid: ME, stream: OTHER } },
  push({ type: "welcome", stream: SECOND, you: ME, chat: [] }),
  { op: "finish" },
  set({ playFail: null }),
  invoke("spectate_stop"),
  invoke("spectate_getState"),
  // A uid that is not text goes on as it is: to the session store (which looks it up by String(uid)), and to the chat
  // file as `you`.
  invoke("spectate_list", { uid: 5 }),
  invoke("spectate_list", { uid: null }),
  invoke("spectate_list", {}),
  invoke("spectate_list", { uid: { a: 1 } }),
  invoke("spectate_list", { uid: [ME, 2, null] }),
  invoke("spectate_list", { uid: true }),
  invoke("spectate_list", { uid: { $ppo: "number", v: "NaN" } }),
  // (utils/ipc.ts writes the payload as JSON after the handler: a BigInt in it rejects then.)
  invoke("spectate_list", { uid: { $ppo: "bigint", v: "12" } }),
  invoke("spectate_setAutoPlay", { on: false, extra: { $ppo: "bigint", v: "1" } }),
  { op: "begin", channel: "spectate_watch", payload: { uid: 7, stream: "cccccccccccc" } },
  invoke("spectate_stop"),
  { op: "finish" },
  { op: "begin", channel: "spectate_watch", payload: { stream: "cccccccccccc" } },
  invoke("spectate_stop"),
  { op: "finish" },
  // No payload at all: the handlers that destructure one throw.
  invoke("spectate_list", null),
  invoke("spectate_watch", null),
  invoke("spectate_setAutoPlay", null),
  invoke("spectate_setAutoPlayGames", null),
  invoke("spectate_stop", null),
  invoke("spectate_getState", null),
];

async function main() {
  const logs: string[] = [];
  electronLog.transports.console.level = false;
  electronLog.transports.file.level = false;
  const capture = (message: { level: string; scope?: string; data: unknown[] }) => {
    // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
    if (message.scope !== "ipc") {
      logs.push(`${message.level} (${message.scope ?? ""}) ${message.data.map(String).join(" ")}`);
    }
  };
  (electronLog.transports as unknown as Record<string, unknown>).capture = Object.assign(capture, { level: "silly" });

  const tidy = (text: string) =>
    text
      .split(JSON.stringify(dir).slice(1, -1))
      .join("<dir>")
      .split(dir)
      .join("<dir>")
      .replace(/spectate-([0-9a-f]{12})-[0-9a-z]+/g, "spectate-$1-<t>");
  const told = (value: unknown) => JSON.parse(tidy(JSON.stringify(value)));

  // ------------------------------------------------------------ the server
  const requests: { line: string; headers: string[]; body: string }[] = [];
  const sockets = new Set<net.Socket>();
  let stream: net.Socket | null = null;
  const reply = (socket: net.Socket, status: number, body: Json) => {
    const text = JSON.stringify(body);
    socket.write(
      `HTTP/1.1 ${status} Status\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(
        text,
      )}\r\n\r\n${text}`,
    );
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
        const p = first.split(" ")[1].split("?")[0];
        if (p === "/v1/live") {
          reply(socket, 200, { games: [FIRST, SECOND, PLAYING] });
        } else if (p.endsWith("/watch")) {
          stream = socket;
          socket.write("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n");
        } else if (p.endsWith("/chat")) {
          reply(socket, 200, { line: chatLine(500, ME, "me", JSON.parse(body).text) });
        } else if (p.endsWith("/spectators")) {
          reply(socket, 200, {
            spectators: [{ uid: BOB, displayName: "bob", connectCode: "BOB#1" }],
            next: null,
            count: 3,
          });
        } else {
          reply(socket, 404, { error: { code: "not_found", message: "Not found" } });
        }
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(PIPE, resolve));
  globalThis.fetch = await fetchOver(PIPE);

  // ------------------------------------------------------------ the stand-ins
  const world: World = {
    token: "token-of-the-session",
    open: false,
    status: null,
    closeOnEnd: true,
    disableChat: false,
    dirFails: null,
    dirIsFile: false,
    playFail: null,
    onlineUnderFile: false,
  };
  const calls: unknown[] = [];
  const settingListeners: [string, () => void][] = [];
  let lastCommandId: string | null = null;
  const spectateDir = path.join(dir, "Playback", "Spectate");
  const onlineDir = path.join(dir, "Online");
  fs.mkdirSync(path.join(spectateDir, "old"), { recursive: true });
  fs.writeFileSync(path.join(spectateDir, "old", "1.brep"), "an old game");
  fs.writeFileSync(path.join(dir, "a-file"), "");
  const accountsManager = {
    sessionToken: async (uid: string) => {
      // (The store reads `sessions[uid]`: by String(uid).)
      calls.push(["sessionToken", String(uid)]);
      return world.token ?? undefined;
    },
  };
  let setupFails = true;
  const dolphinManager = {
    spectateDir: () => {
      calls.push(["spectateDir"]);
      if (setupFails) {
        throw new Error("the playback install is not there");
      }
      if (world.dirFails !== null) {
        throw new Error(world.dirFails);
      }
      return world.dirIsFile ? path.join(dir, "a-file") : spectateDir;
    },
    netplayOnlineDir: () => {
      calls.push(["netplayOnlineDir"]);
      return world.onlineUnderFile ? path.join(dir, "a-file", "Online") : onlineDir;
    },
    writePlaybackChat: async (id: string, chat: unknown) => {
      calls.push(["writePlaybackChat", id, JSON.parse(JSON.stringify(chat))]);
      return world.open;
    },
    writePlaybackSpectators: async (id: string, list: unknown) => {
      calls.push(["writePlaybackSpectators", id, JSON.parse(JSON.stringify(list))]);
      return world.open;
    },
    launchPlaybackDolphin: async (id: string, comm: any, options: unknown) => {
      calls.push(["launchPlaybackDolphin", id, JSON.parse(JSON.stringify(comm)), options]);
      lastCommandId = comm.commandId;
      if (world.playFail !== null) {
        throw new Error(world.playFail);
      }
      world.open = true;
    },
    playbackStatus: async (id: string) => {
      if (id !== "playback") {
        calls.push(["playbackStatus", id]);
      }
      return world.status === null
        ? null
        : JSON.parse(JSON.stringify(world.status).split('"<last>"').join(JSON.stringify(lastCommandId)));
    },
    isPlaybackOpen: (id: string) => {
      if (id !== "playback") {
        calls.push(["isPlaybackOpen", id]);
      }
      return world.open;
    },
    closePlaybackDolphin: (id: string) => {
      calls.push(["closePlaybackDolphin", id]);
      world.open = false;
    },
  };
  const settingsManager = {
    getDisableChat: () => {
      calls.push(["getDisableChat"]);
      return world.disableChat;
    },
    getCloseDolphinAfterSpectating: () => {
      calls.push(["getCloseDolphinAfterSpectating"]);
      return world.closeOnEnd;
    },
    onSettingChange: (key: string, listener: () => void) => {
      calls.push(["onSettingChange", key]);
      settingListeners.push([key, listener]);
    },
  };

  const filesOf = (root: string): Record<string, string> => {
    const out: Record<string, string> = {};
    const walk = (at: string) => {
      for (const name of fs.readdirSync(at).sort()) {
        const p = path.join(at, name);
        if (fs.statSync(p).isDirectory()) {
          out[`${path.relative(root, p)}/`] = "";
          walk(p);
        } else {
          out[path.relative(root, p)] = fs.readFileSync(p).toString("hex");
        }
      }
    };
    walk(root);
    return out;
  };
  let vanished = 0;
  /** The folder's size as JSON, or a new number when something went while it was read (the disk is still changing). */
  const filesNow = () => {
    try {
      return JSON.stringify(filesOf(dir)).length;
    } catch (err: any) {
      if (err?.code !== "ENOENT") {
        throw err;
      }
      vanished += 1;
      return -vanished;
    }
  };
  const activity = () => events.length + calls.length + requests.length + logs.length + filesNow();
  /** Until nothing has happened for a while. */
  const settle = async () => {
    let last = activity();
    for (let quiet = 0, turns = 0; quiet < 40 && turns < 2000; turns++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
      const next = activity();
      quiet = next === last ? quiet + 1 : 0;
      last = next;
    }
  };
  const seen = { calls: 0, requests: 0, logs: 0 };
  const taken = () => {
    const out = {
      events: events.splice(0, events.length),
      calls: calls.slice(seen.calls),
      requests: requests.slice(seen.requests).map((r) => ({
        line: r.line,
        headers: r.headers
          .map((h) => [h.slice(0, h.indexOf(":")).toLowerCase(), h.slice(h.indexOf(":") + 1).trim()])
          .filter(([name]) => ["authorization", "user-agent", "accept", "content-type"].includes(name))
          .map(([name, value]) => `${name}: ${value}`)
          .sort(),
        body: r.body,
      })),
      log: logs.slice(seen.logs),
    };
    seen.calls = calls.length;
    seen.requests = requests.length;
    seen.logs = logs.length;
    return told(out);
  };

  const setupSpectateIpc = require("@spectate/setup").default;
  const deps = { accountsManager, accountsApi: "http://127.0.0.1:4321//", dolphinManager, settingsManager };
  // setup.ts's first line, when the Dolphin manager has no playback install to name.
  let setupError: unknown = null;
  try {
    setupSpectateIpc(deps);
  } catch (err) {
    setupError = String(err);
  }
  const failedSetup = { error: setupError, channels: [...handlers.keys()].sort(), ...taken() };
  setupFails = false;
  setupSpectateIpc(deps);
  await settle();
  const setup = { channels: [...handlers.keys()].sort(), files: told(filesOf(dir)), ...taken() };

  const steps: unknown[] = [];
  let pending: Promise<unknown> | null = null;
  const answer = (promise: Promise<{ result: unknown }>) =>
    promise.then(
      (answered) => encodeForBridge(answered.result),
      (err) => ({ error: String(err) }),
    );
  for (const step of STEPS) {
    let output: unknown = null;
    if (step.op === "invoke") {
      output = await answer(
        handlers.get(step.channel)!({}, step.payload === null ? undefined : decodeFromBridge(step.payload)),
      );
    } else if (step.op === "begin") {
      pending = answer(handlers.get(step.channel)!({}, decodeFromBridge(step.payload)));
    } else if (step.op === "finish") {
      output = await pending;
      pending = null;
    } else if (step.op === "push") {
      for (let waited = 0; !stream && waited < 5000; waited += 10) {
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
      const bytes = Buffer.from(step.text, "utf8");
      stream!.write(Buffer.concat([Buffer.from(`${bytes.length.toString(16)}\r\n`), bytes, Buffer.from("\r\n")]));
    } else if (step.op === "set") {
      Object.assign(world, step.world);
    } else if (step.op === "setting") {
      for (const [key, listener] of settingListeners) {
        if (key === step.key) {
          listener();
        }
      }
    } else {
      output = filesOf(dir);
    }
    await settle();
    steps.push({ ...step, output: told(output), ...taken() });
  }

  for (const socket of sockets) {
    socket.destroy();
  }
  server.close();
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(`${JSON.stringify({ failedSetup, setup, steps }, null, 1)}\n`);
  process.exit(0);
}

void main();
