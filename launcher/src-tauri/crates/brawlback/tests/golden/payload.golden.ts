/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, no-await-in-loop */
/**
 * Brawlback's endpoints given payloads of every odd shape (golden/payload_cases.ts): setup.ts itself
 * (`setupBrawlbackIpc`) with the stand-ins of endpoints.golden.ts, nothing installed and no session stored. Brawlback's
 * server is given as a plain http one that is not on this computer, so a sign-in fails before it asks anything
 * ("Brawlback's server address must be secure (wss://)"); a room to join is never listed. Nothing asks the
 * network or GitHub or runs a program.
 *
 * brawlback_connect, brawlback_watchRooms and brawlback_joinRoom read their payload: each step records the answer in
 * the bridge's form (or the rejection's text), the calls of the stand-ins and the log's lines. The others read none:
 * their steps (the whole payloads, {}, an extra field, an extra BigInt) record whether they answered and the
 * rejection's text.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/payload.golden.ts > src-tauri/crates/brawlback/tests/golden/payload.json
 */
import fs from "fs";
import Module from "module";
import path from "path";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\sweep\\brawlback-payload";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = SCRATCH;
const userData = path.join(dir, "userData");
fs.mkdirSync(userData, { recursive: true });

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const logged: string[] = [];
const opened: string[] = [];

const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};

const reverse = (text: string) => [...text].reverse().join("");

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    const BrowserWindow: any = function BrowserWindow() {
      throw new Error("the script opened a window");
    };
    BrowserWindow.getAllWindows = () => [{ webContents: { send: () => {} } }];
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
        on: () => {},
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
import { encode } from "../../../../../src/tauri/codec";
import { callHandler, oddSteps, payloadMatrix } from "../../../../tools/golden/payload_cases";

/** Files and the local server only: nothing here asks the network. */
const realFetch = globalThis.fetch;
globalThis.fetch = (async (input: Parameters<typeof fetch>[0], init?: Parameters<typeof fetch>[1]) => {
  const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
  if (!url.startsWith("file:") && !url.startsWith("http://127.0.0.1:")) {
    throw new Error(`the script asked the network for ${url}`);
  }
  return realFetch(input, init);
}) as typeof fetch;

const SETTLE_MS = 100;

function mask(text: string): string {
  const escaped = JSON.stringify(dir).slice(1, -1);
  return text
    .split(escaped)
    .join("<dir>")
    .replace(/127\.0\.0\.1:\d+/g, "127.0.0.1:<port>");
}

const FULL = ["brawlback_connect", "brawlback_watchRooms", "brawlback_joinRoom"];

async function main() {
  fs.writeFileSync(path.join(dir, "brawlback.zip"), "not a zip at all");
  fs.writeFileSync(path.join(dir, "pplus.zip"), "not one either");
  for (const key of Object.keys(process.env)) {
    if (key.startsWith("PPO_")) {
      delete process.env[key];
    }
  }
  Object.assign(process.env, {
    PPO_BRAWLBACK_SERVER: "http://brawlback.test",
    PPO_BRAWLBACK_TEST_PLAYER: "1",
    PPO_BRAWLBACK_TEST_NAME: "Payload Tester",
    PPO_BRAWLBACK_ZIP: path.join(dir, "brawlback.zip"),
    PPO_BRAWLBACK_PPLUS_ZIP: path.join(dir, "pplus.zip"),
  });

  const calls: unknown[] = [];
  const netplay = path.join(dir, "netplay");
  const dolphinManager = {
    netplayFolder: () => netplay,
    netplayUserFolder: () => path.join(netplay, "User"),
    plainSdCardImage: () => null,
    closeNetplayForBrawlback: async (patientMs?: number) => {
      calls.push(["closeNetplayForBrawlback", patientMs ?? null]);
    },
    isNetplayRunning: () => false,
    runningOtherGame: () => null,
    setBrawlbackMatch: () => {},
    events: { subscribe: () => {} },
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
  const settingsManager = {
    get: () => ({ settings }),
    updateSettings: async (updates: { key: string; value: unknown }[]) => {
      calls.push(["updateSettings", updates]);
    },
    onSettingChange: () => {},
  };
  const socialClient = { getState: () => ({ queue: null }), onState: () => {} };

  setupBrawlbackIpc({
    dolphinManager: dolphinManager as any,
    settingsManager: settingsManager as any,
    socialClient: socialClient as any,
  });

  await new Promise((resolve) => setTimeout(resolve, 200));
  logged.splice(0, logged.length);
  calls.splice(0, calls.length);
  opened.splice(0, opened.length);

  const steps = [
    ...payloadMatrix("brawlback_connect", () => ({ mode: "sign-in" }), ["mode"]),
    ...payloadMatrix("brawlback_watchRooms", () => ({ watching: false }), ["watching"]),
    ...payloadMatrix("brawlback_joinRoom", () => ({ id: "nope", password: "x" }), ["id", "password"]),
    ...[
      "brawlback_getState",
      "brawlback_cancelJob",
      "brawlback_leaveRoom",
      "brawlback_disconnect",
      "brawlback_remove",
      "brawlback_setUp",
      "brawlback_cancelConnect",
    ].flatMap((channel) => payloadMatrix(channel, () => ({}), [])),
    // (Added later: the values payload_cases.ts' KINDS lacked.)
    ...oddSteps("brawlback_connect", () => ({ mode: "sign-in" }), ["mode"]),
    ...oddSteps("brawlback_watchRooms", () => ({ watching: false }), ["watching"]),
    ...oddSteps("brawlback_joinRoom", () => ({ id: "nope", password: "x" }), ["id", "password"]),
  ];
  const out: unknown[] = [];
  for (const step of steps) {
    const answer = await callHandler(handlers as any, step, encode);
    await new Promise((resolve) => setTimeout(resolve, SETTLE_MS));
    const full = FULL.includes(step.channel);
    const record: Record<string, unknown> = {
      channel: step.channel,
      name: step.name,
      payload: encode(step.payload()),
    };
    if (full) {
      Object.assign(record, answer, {
        calls: calls.splice(0, calls.length),
        log: logged.splice(0, logged.length).filter((line) => !line.startsWith("error (ipc)")),
        opened: opened.splice(0, opened.length),
      });
    } else {
      record.answered = "result" in answer;
      if ("error" in answer) {
        record.error = answer.error;
      }
      calls.splice(0, calls.length);
      logged.splice(0, logged.length);
      opened.splice(0, opened.length);
    }
    out.push(JSON.parse(mask(JSON.stringify(record))));
  }
  fs.rmSync(SCRATCH, { recursive: true, force: true });
  process.stdout.write(
    `${JSON.stringify({ zone: new Intl.DateTimeFormat().resolvedOptions().timeZone, steps: out }, null, 1)}\n`,
  );
  process.exit(0);
}

main().catch((err) => {
  process.stderr.write(`${(err as Error).stack}\n`);
  process.exit(1);
});
