/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, no-await-in-loop */
/**
 * Brawlback's endpoints as the page calls them: setup.ts itself (`setupBrawlbackIpc`) with Electron,
 * the Dolphin manager, the settings manager and the social client stood in for, against the stand-in
 * Brawlback server (testing.ts' startFakeBrawlback) as a test set-up has it (PPO_BRAWLBACK_SERVER, a
 * numbered test player, a release zip from a file). The release zip is not a zip: every set-up fails
 * at its first step, so nothing is installed and nothing asks GitHub or runs a program. A session is
 * stored before the start, with a token the server does not know: the start 5 s after setup.ts ends
 * it.
 *
 * Each step invokes a channel (or changes a stand-in, or calls a hook setup.ts gave it) and records
 * the answer as the page has it (or the rejection's text), the states sent to the page (the job's
 * byte counts and the room list left out, a state equal to the one before dropped), the calls made
 * of the stand-ins, the log's lines, what the stand-in server saw, the files of userData (the
 * session's token decrypted, a token from the server written "<token>") and of the netplay folder.
 * The steps themselves are in the file, for the Rust test to run.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/endpoints.golden.ts > src-tauri/crates/brawlback/tests/golden/endpoints.json
 */
import fs from "fs";
import Module from "module";
import net from "net";
import path from "path";
import { pathToFileURL } from "url";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });
net.setDefaultAutoSelectFamily(false);

const SCRATCH = process.env.PPO_GOLDEN_SCRATCH
  ? path.join(process.env.PPO_GOLDEN_SCRATCH, "brawlback", "endpoints")
  : "E:\\brawl-online-testing\\tauri-launcher\\brawlback\\endpoints";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = SCRATCH;
const userData = path.join(dir, "userData");
fs.mkdirSync(userData, { recursive: true });

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, any][] = [];
const logged: string[] = [];
const opened: string[] = [];
const quitListeners: (() => void)[] = [];

const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};

/** safeStorage's stand-in: the text's characters backwards. */
const reverse = (text: string) => [...text].reverse().join("");

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    const BrowserWindow: any = function BrowserWindow() {
      throw new Error("the script opened a window");
    };
    BrowserWindow.getAllWindows = () => [
      { webContents: { send: (channel: string, payload: unknown) => sent.push([channel, payload]) } },
    ];
    return {
      app: {
        isPackaged: false,
        getPath: (name: string) => {
          if (name !== "userData") {
            throw new Error(`app.getPath(${name})`);
          }
          return userData;
        },
        whenReady: async () => {},
        on: (event: string, listener: () => void) => {
          if (event === "will-quit") {
            quitListeners.push(listener);
          }
        },
      },
      safeStorage: {
        isEncryptionAvailable: () => true,
        encryptString: (plain: string) => Buffer.from(reverse(plain), "utf8"),
        decryptString: (encrypted: Buffer) => reverse(encrypted.toString("utf8")),
      },
      shell: {
        openExternal: async (url: string) => {
          opened.push(url);
        },
      },
      screen: {},
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow,
    };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: { ...logOf(""), scope: (name: string) => logOf(name) } };
  }
  return originalLoad.call(this, request, ...rest);
};

import setupBrawlbackIpc from "../../../../../src/dolphin/brawlback/setup";
import type { FakeBrawlback } from "../../../../../src/dolphin/brawlback/testing";
import { until } from "../../../../../src/dolphin/brawlback/testing";
import type { BrawlbackState } from "../../../../../src/dolphin/brawlback/types";
import { DolphinEventType, DolphinLaunchType } from "../../../../../src/dolphin/types";
import { encode } from "../../../../../src/tauri/codec";

/** testing.ts' startFakeBrawlback, its `import()` made as Node makes it, on a fixed port (manager.golden.ts). */
async function startFakeBrawlback(): Promise<FakeBrawlback> {
  const file = path.resolve(__dirname, "../../../../../../tools/staging/fake_brawlback.mjs");
  // eslint-disable-next-line @typescript-eslint/no-implied-eval
  const load = new Function("url", "return import(url)") as (url: string) => Promise<unknown>;
  const module = (await load(pathToFileURL(file).href)) as {
    startFakeBrawlback: (opts?: { port?: number }) => Promise<FakeBrawlback>;
  };
  for (let port = 21_400; ; port++) {
    try {
      return await module.startFakeBrawlback({ port });
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== "EADDRINUSE" || port > 21_600) {
        throw err;
      }
    }
  }
}

const WAIT = 60_000;
/** How long a step without anything to wait for is given before it is recorded. */
const SETTLE_MS = 300;
const STALE_TOKEN = "stale-token";

/** Files and the stand-in server on this computer only: nothing here asks the network. */
const realFetch = globalThis.fetch;
globalThis.fetch = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
  const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
  if (!url.startsWith("file:") && !url.startsWith("http://127.0.0.1:")) {
    throw new Error(`the script asked the network for ${url}`);
  }
  return realFetch(input, init);
}) as typeof fetch;

/**
 * What reaches the page (an answer, an event's payload) in the bridge's form (codec.ts encode), which keeps a key
 * whose value is undefined as Electron's clone does (JSON.stringify drops it).
 */
const forPage = (value: unknown): unknown => (value === undefined ? undefined : encode(value));

/** The state as recorded (in the bridge's form): the job without its byte counts, no room list. */
function shown(state: BrawlbackState): unknown {
  const copy = encode(state) as Record<string, unknown>;
  const job = state.job as Record<string, unknown> | null;
  copy.job = job ? encode(Object.fromEntries(["kind", "phase"].filter((k) => k in job).map((k) => [k, job[k]]))) : null;
  delete copy.rooms;
  return copy;
}

/** Every file under `root`: its path from there with "/", and its size (none for state.json: it holds times). */
function filesOf(root: string): [string, number | null][] {
  const out: [string, number | null][] = [];
  const walk = (folder: string, prefix: string) => {
    for (const name of fs.readdirSync(folder)) {
      const full = path.join(folder, name);
      const relative = prefix ? `${prefix}/${name}` : name;
      if (fs.statSync(full).isDirectory()) {
        walk(full, relative);
      } else {
        out.push([relative, name === "state.json" ? null : fs.statSync(full).size]);
      }
    }
  };
  if (fs.existsSync(root)) {
    walk(root, "");
  }
  return out.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
}

/** userData's two files: the account's text, the sessions with their tokens decrypted. */
function userDataFiles(): unknown {
  const read = (name: string) => {
    try {
      return fs.readFileSync(path.join(userData, name), "utf8");
    } catch {
      return null;
    }
  };
  const sessions = read("brawlback-session.json");
  let decoded: unknown = sessions;
  if (sessions !== null) {
    const parsed = JSON.parse(sessions) as { version: number; sessions: Record<string, string> };
    const tokens: Record<string, string> = {};
    for (const [key, stored] of Object.entries(parsed.sessions)) {
      const token = stored.startsWith("enc:")
        ? reverse(Buffer.from(stored.slice(4), "base64").toString("utf8"))
        : `plain ${stored.slice(6)}`;
      tokens[key] = token === STALE_TOKEN ? token : `${stored.slice(0, 4)}<token>`;
    }
    decoded = { version: parsed.version, sessions: tokens };
  }
  return { account: read("brawlback-account.json"), sessions: decoded };
}

/** The temporary folder, the ports and the server's random ids, masked (manager.golden.ts). */
function mask(text: string): string {
  const escaped = JSON.stringify(dir).slice(1, -1);
  return text
    .split(escaped)
    .join("<dir>")
    .split(pathToFileURL(dir).toString())
    .join("<dir-url>")
    .replace(/127\.0\.0\.1:\d+/g, "127.0.0.1:<port>")
    .replace(/\b[0-9a-f]{24}\b/g, "<id>")
    .replace(/connection check [0-9a-f]{8}:/g, "connection check <id>:")
    .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z/g, "<date>")
    .replace(/"mtimeMs":[0-9.e+-]+/g, '"mtimeMs":0');
}

/** What the steps wait for, by name (the Rust test has the same). */
type Seen = { states: BrawlbackState[]; last: BrawlbackState | null };
const conditions: Record<string, (seen: Seen) => boolean> = {
  signedOut: (seen) => seen.states.some((s) => s.account === null),
  setUpFailed: (seen) => seen.states.some((s) => s.error !== null && s.job === null),
  discUnknown: (seen) => seen.states.some((s) => s.disc.status === "unknown"),
  disabled: (seen) => seen.states.some((s) => !s.enabled),
  roomsListed: (seen) => seen.states.some((s) => s.rooms !== null),
};

/** The steps: an op and what it takes. */
const STEPS: Record<string, unknown>[] = [
  { name: "the state at the start", op: "invoke", channel: "brawlback_getState", payload: {} },
  { name: "the start ends the stored session", op: "wait", until: "signedOut" },
  { name: "connect", op: "invoke", channel: "brawlback_connect", payload: { mode: "sign-in" }, until: "setUpFailed" },
  { name: "set up again", op: "invoke", channel: "brawlback_setUp", payload: {}, until: "setUpFailed" },
  { name: "cancel the job", op: "invoke", channel: "brawlback_cancelJob", payload: {} },
  {
    name: "watch rooms",
    op: "invoke",
    channel: "brawlback_watchRooms",
    payload: { watching: true },
    until: "roomsListed",
  },
  {
    name: "join a room that is not there",
    op: "invoke",
    channel: "brawlback_joinRoom",
    payload: { id: "nope", password: "x" },
  },
  { name: "leave the room", op: "invoke", channel: "brawlback_leaveRoom", payload: {} },
  { name: "stop watching rooms", op: "invoke", channel: "brawlback_watchRooms", payload: { watching: false } },
  { name: "the disc changes", op: "setting", key: "isoPath", value: "disc.iso", until: "discUnknown" },
  { name: "crossplay off", op: "setting", key: "brawlbackCrossplay", value: false, until: "disabled" },
  { name: "our game opens", op: "netplay", running: true },
  {
    name: "our Unranked search",
    op: "social",
    queue: { state: "searching", mode: "unranked", since: "2026-12-14T10:00:00.000Z" },
  },
  { name: "our game closes", op: "netplayClosed" },
  { name: "the match hook", op: "inMatch" },
  { name: "cancel connecting", op: "invoke", channel: "brawlback_cancelConnect", payload: {} },
  { name: "remove", op: "invoke", channel: "brawlback_remove", payload: {} },
  { name: "disconnect", op: "invoke", channel: "brawlback_disconnect", payload: {} },
  { name: "the netplay folder moves", op: "folder", folder: "netplay2" },
  { name: "the state of the new folder", op: "invoke", channel: "brawlback_getState", payload: {} },
  { name: "connect without a mode", op: "invoke", channel: "brawlback_connect", payload: {}, until: "setUpFailed" },
  { name: "quit", op: "quit" },
];

async function main() {
  const fake = await startFakeBrawlback();
  fs.writeFileSync(path.join(dir, "brawlback.zip"), "not a zip at all");
  fs.writeFileSync(path.join(dir, "pplus.zip"), "not one either");
  fs.writeFileSync(path.join(dir, "disc.iso"), "a disc");
  const tokenFile = {
    version: 1,
    sessions: { brawlback: `enc:${Buffer.from(reverse(STALE_TOKEN)).toString("base64")}` },
  };
  fs.writeFileSync(path.join(userData, "brawlback-session.json"), JSON.stringify(tokenFile));
  fs.writeFileSync(
    path.join(userData, "brawlback-account.json"),
    JSON.stringify({
      id: "stale-account",
      username: "stale",
      display_name: "Stale Player",
      avatar_url: "https://avatars.test/a.png",
    }),
  );
  const env: Record<string, string> = {
    PPO_BRAWLBACK_SERVER: `  ${fake.serverUrl}  `,
    PPO_BRAWLBACK_TEST_PLAYER: "1",
    PPO_BRAWLBACK_TEST_NAME: "Endpoint Tester",
    PPO_BRAWLBACK_ZIP: path.join(dir, "brawlback.zip"),
    PPO_BRAWLBACK_PPLUS_ZIP: path.join(dir, "pplus.zip"),
    PPO_BRAWLBACK_DOLPHIN_ARGS: "not json",
    PPO_BRAWLBACK_DOLPHIN_INI: "{",
  };
  for (const key of Object.keys(process.env)) {
    if (key.startsWith("PPO_")) {
      delete process.env[key];
    }
  }
  Object.assign(process.env, env);

  const calls: unknown[] = [];
  let netplay = path.join(dir, "netplay");
  let running = false;
  let inMatch: () => boolean = () => {
    throw new Error("no match hook");
  };
  const closedListeners: ((event: unknown) => void)[] = [];
  const dolphinManager = {
    netplayFolder: () => netplay,
    netplayUserFolder: () => path.join(netplay, "User"),
    plainSdCardImage: () => null,
    closeNetplayForBrawlback: async (patientMs?: number) => {
      calls.push(["closeNetplayForBrawlback", patientMs ?? null]);
    },
    isNetplayRunning: () => running,
    runningOtherGame: () => null,
    setBrawlbackMatch: (hook: () => boolean) => {
      calls.push(["setBrawlbackMatch"]);
      inMatch = hook;
    },
    events: { subscribe: (listener: (event: unknown) => void) => closedListeners.push(listener) },
  };
  const settings: Record<string, unknown> = {
    isoPath: null,
    enableNetplayReplays: true,
    brawlbackCrossplay: false,
    brawlbackDelay: null,
    brawlbackBuffer: 2,
    brawlbackMaxPing: 150,
    enableMusic: false,
    themeColor: "#123456",
  };
  const settingListeners: [string, () => void][] = [];
  const change = (key: string, value: unknown) => {
    settings[key] = value;
    settingListeners.filter(([k]) => k === key).forEach(([, listener]) => listener());
  };
  const settingsManager = {
    get: () => ({ settings }),
    updateSettings: async (updates: { key: string; value: unknown }[]) => {
      calls.push(["updateSettings", updates]);
      updates.forEach(({ key, value }) => change(key, value));
    },
    onSettingChange: (key: string, listener: () => void) => {
      calls.push(["onSettingChange", key]);
      settingListeners.push([key, listener]);
    },
  };
  let queue: unknown = null;
  const socialListeners: ((state: unknown) => void)[] = [];
  const socialClient = {
    getState: () => ({ queue }),
    onState: (listener: (state: unknown) => void) => socialListeners.push(listener),
  };

  const record: Record<string, unknown> = { stepsRun: STEPS };
  let last: unknown = null;
  let lastRaw: BrawlbackState | null = null;
  /** The states sent since the last step, as recorded (a state equal to the one before dropped). */
  const states = (): unknown[] => {
    const out: unknown[] = [];
    for (const [channel, payload] of sent.splice(0, sent.length)) {
      if (channel !== "brawlback_state") {
        out.push([channel, forPage(payload)]);
        continue;
      }
      lastRaw = payload as BrawlbackState;
      const s = shown(payload as BrawlbackState);
      if (JSON.stringify(s) !== JSON.stringify(last)) {
        out.push(s);
        last = s;
      }
    }
    return out;
  };
  let eventsSeen = 0;
  const told = (extra: Record<string, unknown>) => {
    const events = fake.events.slice(eventsSeen);
    eventsSeen = fake.events.length;
    return JSON.parse(
      mask(
        JSON.stringify({
          ...extra,
          states: states(),
          calls: calls.splice(0, calls.length),
          // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
          log: logged.splice(0, logged.length).filter((line) => !line.startsWith("error (ipc)")),
          opened: opened.splice(0, opened.length),
          server: events,
          userData: userDataFiles(),
          netplay: filesOf(netplay),
        }),
      ),
    );
  };

  const brawlback = setupBrawlbackIpc({
    dolphinManager: dolphinManager as any,
    settingsManager: settingsManager as any,
    socialClient: socialClient as any,
  });
  record.setup = told({
    channels: [...handlers.keys()],
    returned: typeof brawlback,
    quitListeners: quitListeners.length,
  });

  const steps: unknown[] = [];
  for (const step of STEPS) {
    const sentBefore = sent.length;
    const seen = (): Seen => {
      const list = sent
        .slice(sentBefore)
        .filter(([c]) => c === "brawlback_state")
        .map(([, p]) => p as BrawlbackState);
      return { states: list, last: list[list.length - 1] ?? lastRaw };
    };
    let answer: unknown = null;
    let rooms: unknown;
    try {
      if (step.op === "invoke") {
        const answered = await handlers.get(step.channel as string)!({}, step.payload);
        answer = answered.result;
        const state = (answer as { state?: BrawlbackState } | null)?.state;
        if (step.channel === "brawlback_getState") {
          answer = shown(answer as BrawlbackState);
        } else if (state) {
          answer = { ...(encode(answer) as object), state: shown(state) };
        } else {
          answer = forPage(answer);
        }
      } else if (step.op === "wait") {
        // (Nothing to do: the condition below.)
      } else if (step.op === "setting") {
        const value = step.key === "isoPath" ? path.join(dir, step.value as string) : step.value;
        change(step.key as string, value);
      } else if (step.op === "netplay") {
        running = step.running as boolean;
      } else if (step.op === "social") {
        queue = step.queue;
        socialListeners.forEach((listener) => listener({ queue }));
      } else if (step.op === "netplayClosed") {
        running = false;
        closedListeners.forEach((listener) =>
          listener({ type: DolphinEventType.CLOSED, dolphinType: DolphinLaunchType.NETPLAY }),
        );
      } else if (step.op === "inMatch") {
        answer = inMatch();
      } else if (step.op === "folder") {
        netplay = path.join(dir, step.folder as string);
      } else if (step.op === "quit") {
        quitListeners.forEach((listener) => listener());
      }
      if (step.until) {
        await until(() => conditions[step.until as string](seen()), step.until as string, WAIT);
      }
      await new Promise((resolve) => setTimeout(resolve, SETTLE_MS));
      if (step.until === "roomsListed") {
        rooms = forPage(seen().states.find((s) => s.rooms !== null)?.rooms);
      }
    } catch (err) {
      answer = { thrown: String(err) };
    }
    steps.push(told({ step: step.name, answer, ...(rooms === undefined ? {} : { rooms }) }));
  }
  record.steps = steps;
  await fake.close();
  process.stdout.write(`${JSON.stringify(record, null, 1)}\n`);
  process.exit(0);
}

main().catch((err) => {
  process.stderr.write(`${(err as Error).stack}\n`);
  process.exit(1);
});
