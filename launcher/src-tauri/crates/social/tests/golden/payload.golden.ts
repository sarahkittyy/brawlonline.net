/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires */
/**
 * Payload values the social endpoints are given, as the Electron launcher's main process gets them (a
 * structured clone of what the page sent), for crates/social (tests/payload.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/payload.golden.ts > src-tauri/crates/social/tests/golden/payload.json
 *
 * - `values`: for each value, what the Tauri page's bridge sends of it (`wire`, codec.ts `encode`), and of its clone
 *   `!!v`, `String(v)` (or the error it throws), `JSON.stringify({ x: v })` (or the error it throws), and the pairs of
 *   values (each cloned on its own) that are `===`.
 * - `steps`: setup.ts's handlers (`setupSocialIpc`) called in turn with a clone of each payload, the client not
 *   connected: the answer, or the rejection as the page reads it, and the game's ignore list file after the step.
 */
import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "social-payload-"));
const onlineDir = path.join(scratch, "Online");
fs.mkdirSync(onlineDir);

type Handler = (event: unknown, payload: unknown) => Promise<{ result: unknown }>;
const handlers = new Map<string, Handler>();
const quiet = () => {};
const fakeLog: any = { error: quiet, warn: quiet, info: quiet, verbose: quiet, debug: quiet, silly: quiet };
fakeLog.scope = () => fakeLog;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "electron") {
    return {
      app: { getPath: () => scratch },
      ipcMain: {
        handle: (name: string, handler: Handler) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      BrowserWindow: { getAllWindows: () => [] },
      ipcRenderer: {},
    };
  }
  return originalLoad.call(this, request, ...rest);
};

const { encode } = require("../../../../../src/tauri/codec");
const setupSocialIpc = require("../../../../../src/social/setup").default;

const uid = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [BOB, CAROL] = ["b", "c"].map(uid);

/** Each value with a name; a function makes a new one for each use. */
const values: [string, () => unknown][] = [
  ["undefined", () => undefined],
  ["null", () => null],
  ["true", () => true],
  ["false", () => false],
  ["0", () => 0],
  ["-0", () => -0],
  ["1", () => 1],
  ["-1.5", () => -1.5],
  ["1e21", () => 1e21],
  ["5e-7", () => 5e-7],
  ["NaN", () => NaN],
  ["Infinity", () => Infinity],
  ["-Infinity", () => -Infinity],
  ["0n", () => BigInt(0)],
  ["1n", () => BigInt(1)],
  ["-5n", () => BigInt(-5)],
  ["big n", () => BigInt("123456789012345678901234567890")],
  ['""', () => ""],
  ['"a"', () => "a"],
  ['"0"', () => "0"],
  ['"false"', () => "false"],
  ["uid", () => BOB],
  ["[]", () => []],
  ["[uid]", () => [BOB]],
  ["[[uid]]", () => [[BOB]]],
  ["[uid, null]", () => [BOB, null]],
  ["[null]", () => [null]],
  ["[undefined]", () => [undefined]],
  ["[undefined, uid]", () => [undefined, BOB]],
  ["mixed array", () => [1, "a", null, true, -0, NaN, [2, [3]], {}]],
  ["{}", () => ({})],
  ["{a: 1}", () => ({ a: 1 })],
  ["object with the tag's key", () => ({ $ppo: "number", v: "NaN" })],
  ["object, index keys", () => ({ b: 1, 1: 2, u: undefined, 0: NaN, n: null })],
  ["nested", () => ({ a: [NaN, -0, Infinity, undefined], d: new Date(0), m: new Map([[1, 2]]) })],
  ["Date 0", () => new Date(0)],
  ["Date NaN", () => new Date(NaN)],
  ["Date -1e15", () => new Date(-1e15)],
  ["Date 8.64e15", () => new Date(8.64e15)],
  ["Date 1765000000123", () => new Date(1765000000123)],
  ["Uint8Array", () => new Uint8Array([1, 2, 255])],
  ["empty Uint8Array", () => new Uint8Array([])],
  ["Uint8ClampedArray", () => new Uint8ClampedArray([300, 7])],
  ["Int8Array", () => new Int8Array([-1, 127])],
  ["Int16Array", () => new Int16Array([-1, 300])],
  ["Uint16Array", () => new Uint16Array([65535])],
  ["Int32Array", () => new Int32Array([-2147483648])],
  ["Uint32Array", () => new Uint32Array([4294967295])],
  ["Float32Array", () => new Float32Array([0.1, -0, NaN])],
  ["Float64Array", () => new Float64Array([0.1, 1e21, Infinity])],
  ["BigInt64Array", () => new BigInt64Array([BigInt(-1)])],
  ["BigUint64Array", () => new BigUint64Array([BigInt(1)])],
  ["empty BigInt64Array", () => new BigInt64Array([])],
  ["ArrayBuffer", () => new ArrayBuffer(2)],
  ["DataView", () => new DataView(new ArrayBuffer(2))],
  [
    "Map",
    () =>
      new Map<unknown, unknown>([
        [1, 2],
        ["a", BOB],
      ]),
  ],
  ["empty Set", () => new Set()],
  ["Set", () => new Set([BOB])],
  ["Error", () => new Error("x")],
  ["Error without a message", () => new Error()],
  ["TypeError of a uid", () => new TypeError(BOB)],
  ["RangeError", () => new RangeError("r")],
  [
    "Error named otherwise",
    () => {
      const e = new Error("m");
      e.name = "Custom";
      return e;
    },
  ],
  [
    "Error named nothing",
    () => {
      const e = new Error(BOB);
      e.name = "";
      return e;
    },
  ],
];

const attempt = (f: () => unknown) => {
  try {
    return { value: f() };
  } catch (err) {
    return { error: String(err) };
  }
};

const valueCases = values.map(([name, make]) => {
  const clone = structuredClone(make());
  return {
    name,
    wire: encode(make()),
    truthy: !!clone,
    string: attempt(() => String(clone)),
    json: attempt(() => JSON.stringify({ x: clone })),
  };
});
const equal: [string, string][] = [];
for (const [a, makeA] of values) {
  for (const [b, makeB] of values) {
    if (structuredClone(makeA()) === structuredClone(makeB())) {
      equal.push([a, b]);
    }
  }
}

type Step = { channel: string; payload: () => unknown };
const steps: Step[] = [];
const channels = [
  "social_connect",
  "social_disconnect",
  "social_getState",
  "social_sendMessage",
  "social_invite",
  "social_answerInvite",
  "social_dismissInvite",
  "social_setIgnored",
  "social_sendFriendRequest",
  "social_friendAction",
  "social_dismissRequestPopup",
  "social_markRead",
  "social_setFeeds",
  "social_history",
  "social_conversations",
  "social_ignoredPlayers",
  "social_sendGlobal",
  "social_loadOlderGlobal",
  "social_deleteGlobal",
  "social_reportGlobal",
  "social_reportDm",
];
// A payload that is not an object.
for (const channel of channels) {
  for (const payload of [() => undefined, () => null, () => 5, () => "x", () => [], () => true]) {
    steps.push({ channel, payload });
  }
}
// The ignore list without a connection: the file only, added or taken off by `ignored`'s truth.
for (const [, make] of values) {
  steps.push({ channel: "social_setIgnored", payload: () => ({ uid: CAROL, ignored: make() }) });
  steps.push({ channel: "social_setIgnored", payload: () => ({ uid: CAROL, ignored: true }) });
}
for (const [, make] of values) {
  steps.push({ channel: "social_markRead", payload: () => ({ uid: make() }) });
  steps.push({ channel: "social_setFeeds", payload: () => ({ want: { rooms: make(), live: make() } }) });
  steps.push({ channel: "social_setFeeds", payload: () => ({ want: make() }) });
  steps.push({ channel: "social_connect", payload: () => ({ uid: make() }) });
  // (A uid connects: to a server that is not there, until this.)
  steps.push({ channel: "social_disconnect", payload: () => ({}) });
  steps.push({ channel: "social_answerInvite", payload: () => ({ id: make(), accept: make() }) });
  steps.push({ channel: "social_deleteGlobal", payload: () => ({ id: make() }) });
  steps.push({ channel: "social_reportDm", payload: () => ({ uid: BOB, lines: make() }) });
  steps.push({ channel: "social_history", payload: () => ({ uid: make(), before: make() }) });
  steps.push({ channel: "social_friendAction", payload: () => ({ action: make(), uid: make() }) });
}

async function main() {
  setupSocialIpc({
    accountsManager: { sessionToken: async () => undefined },
    accountsApi: "http://127.0.0.1:9/",
    dolphinManager: { netplayOnlineDir: () => onlineDir },
  });
  const hiddenFile = path.join(onlineDir, "chat-hidden.json");
  const out = [];
  for (const step of steps) {
    const handler = handlers.get(step.channel);
    if (!handler) {
      throw new Error(`no handler for ${step.channel}`);
    }
    let answer: unknown;
    try {
      answer = { result: encode((await handler({}, structuredClone(step.payload()))).result) };
    } catch (err) {
      answer = { rejected: `Error invoking remote method '${step.channel}': ${err}` };
    }
    out.push({
      channel: step.channel,
      payload: encode(step.payload()),
      ...answer,
      hidden: fs.existsSync(hiddenFile) ? fs.readFileSync(hiddenFile, "utf8") : null,
    });
  }
  // An error's stack names this script's place on disk: not compared.
  const noStack = (key: string, value: unknown) => (key === "stack" ? "<stack>" : value);
  console.log(JSON.stringify({ values: valueCases, equal, steps: out }, noStack, 1));
  fs.rmSync(scratch, { recursive: true, force: true });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
