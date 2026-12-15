/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires, no-await-in-loop, max-classes-per-file */
/**
 * Discord's two endpoints given payloads of every odd shape (tools/golden/payload_cases.ts): discord/setup.ts itself
 * (`setupDiscordIpc`), a setup of its own for each step, its `DiscordRpc` given a stand-in Discord app (the module
 * `./discord_rpc` is replaced by a subclass whose `connect` answers the handshake with READY in memory: the real pipe
 * is never opened). discord_setActivity: every whole payload, every kind of `activity`, every field of an activity
 * given every kind, the party's numbers and the buttons' fields too; discord_gameState (no Dolphin running): every
 * whole payload. Each step has the answer as the bridge sends it (or the rejection's text), the SET_ACTIVITY frames
 * the stand-in got (their JSON text), what was thrown with nothing to catch it (in the timer that sends) and the
 * log's lines. For crates/social (tests/discord.rs `odd_payloads_reach_discord_as_setup_ts_sends_them`):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/discord_payload.golden.ts > src-tauri/crates/social/tests/golden/discord_payload.json
 */
import { takeLog } from "../../../replays/tests/golden/_mocks";

import { EventEmitter } from "events";
import Module from "module";

import type { PayloadStep } from "../../../../tools/golden/payload_cases";
import { callHandler, KINDS, MISSING, payloadMatrix, withField } from "../../../../tools/golden/payload_cases";

Object.defineProperty(process, "type", { value: "browser" });
process.env.TZ = "Europe/Stockholm";

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const quitting: (() => void)[] = [];
/** The SET_ACTIVITY frames the stand-in got, as their JSON text. */
let frames: string[] = [];
const uncaught: string[] = [];

process.on("uncaughtException", (err) => uncaught.push(String(err)));

/** A Discord app's end in memory: READY for the handshake, every other frame recorded. */
class StandInSocket extends EventEmitter {
  constructor() {
    super();
    setImmediate(() => this.emit("connect"));
  }

  write(buf: Buffer) {
    let rest = buf;
    while (rest.length >= 8) {
      const op = rest.readUInt32LE(0);
      const len = rest.readUInt32LE(4);
      const body = rest.subarray(8, 8 + len).toString("utf8");
      rest = rest.subarray(8 + len);
      if (op === 0) {
        const ready = Buffer.from(JSON.stringify({ cmd: "DISPATCH", evt: "READY", data: { v: 1 } }), "utf8");
        const head = Buffer.alloc(8);
        head.writeUInt32LE(1, 0);
        head.writeUInt32LE(ready.length, 4);
        setImmediate(() => this.emit("data", Buffer.concat([head, ready])));
      } else {
        frames.push(body);
      }
    }
    return true;
  }

  destroy() {
    this.emit("close");
  }
}

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: { on: (name: string, fn: () => void) => name === "will-quit" && quitting.push(fn) },
      ipcMain: { handle: (name: string, handler: any) => handlers.set(name, handler), removeHandler: () => {} },
      ipcRenderer: {},
      BrowserWindow: { getAllWindows: () => [] },
    };
  }
  if (request === "./discord_rpc") {
    const real = originalLoad.call(this, request, ...rest);
    class StandInRpc extends real.DiscordRpc {
      constructor(clientId: string) {
        super(clientId, {
          connect: () => new StandInSocket(),
          paths: () => ["stand-in"],
          pid: 42,
          now: () => 1_000_000,
        });
      }
    }
    return { ...real, DiscordRpc: StandInRpc };
  }
  return originalLoad.call(this, request, ...rest);
};

const ICON = "https://brawlonline.net/assets/icon-512.png";
const activity = () => ({
  details: "Ranked · vs Peachy",
  state: "Game 2",
  startedAt: 1734048000123,
  largeImage: ICON,
  largeText: "Battlefield",
  smallImage: "https://brawlonline.net/assets/mario.png",
  smallText: "Mario",
  party: { size: 2, max: 4 },
  buttons: [{ label: "Watch", url: "https://brawlonline.net/watch" }],
});
const FIELDS = [
  "details",
  "state",
  "startedAt",
  "largeImage",
  "largeText",
  "smallImage",
  "smallText",
  "party",
  "buttons",
];

const inActivity = (make: () => unknown) => () => ({ activity: make() });

async function main() {
  const { encode } = require("../../../../../src/tauri/codec");
  const setupDiscordIpc = require("../../../../../src/social/discord/setup").default;
  const dolphinManager = {
    isNetplayRunning: () => false,
    runningPlusFamily: () => null,
    runningOtherGame: () => null,
    isPlaybackOpen: () => false,
  };

  const steps: PayloadStep[] = [
    ...payloadMatrix("discord_setActivity", () => ({ activity: activity() }), ["activity"]),
  ];
  const channel = "discord_setActivity";
  for (const field of FIELDS) {
    for (const [name, make] of KINDS) {
      steps.push({ channel, name: `activity.${field} ${name}`, payload: inActivity(withField(activity, field, make)) });
    }
  }
  for (const field of ["size", "max"]) {
    for (const [name, make] of KINDS) {
      steps.push({
        channel,
        name: `activity.party.${field} ${name}`,
        payload: inActivity(() => ({ ...activity(), party: withField(() => ({ size: 2, max: 4 }), field, make)() })),
      });
    }
  }
  for (const [name, make] of KINDS) {
    steps.push({
      channel,
      name: `activity.buttons [${name}]`,
      payload: inActivity(() => ({ ...activity(), buttons: [make()].filter((v) => v !== MISSING) })),
    });
  }
  for (const field of ["label", "url"]) {
    for (const [name, make] of KINDS) {
      steps.push({
        channel,
        name: `activity.buttons[0].${field} ${name}`,
        payload: inActivity(() => ({
          ...activity(),
          buttons: [withField(() => ({ label: "Watch", url: "https://brawlonline.net/watch" }), field, make)()],
        })),
      });
    }
  }
  const parties: [string, () => unknown][] = [
    ["texts", () => ({ size: "3", max: "10" })],
    ["text and number", () => ({ size: "3", max: 5 })],
    ["BigInts", () => ({ size: BigInt(1), max: BigInt(2) })],
    ["BigInt and number", () => ({ size: BigInt(3), max: 2.5 })],
    ["BigInt and text", () => ({ size: BigInt(2), max: "3" })],
    ["text and BigInt", () => ({ size: "2", max: BigInt(1) })],
    ["lists", () => ({ size: [2], max: [3] })],
    ["Dates", () => ({ size: new Date(5000), max: new Date(6000) })],
    ["booleans", () => ({ size: true, max: true })],
    ["null max", () => ({ size: 1, max: null })],
    ["max below", () => ({ size: 5, max: 4 })],
    ["Infinity", () => ({ size: 1, max: Infinity })],
    ["texts not numbers", () => ({ size: "b", max: "a" })],
  ];
  for (const [name, make] of parties) {
    steps.push({
      channel,
      name: `activity.party ${name}`,
      payload: inActivity(() => ({ ...activity(), party: make() })),
    });
  }
  const texts: [string, unknown][] = [
    ["short", " a "],
    ["long", "x".repeat(200)],
    ["astral", "\u{1F600}".repeat(130)],
    ["spaces", "\u00a0\u2028 ab \ufeff"],
  ];
  for (const [name, value] of texts) {
    steps.push({
      channel,
      name: `activity.details ${name}`,
      payload: inActivity(() => ({ ...activity(), details: value })),
    });
  }
  steps.push({
    channel,
    name: "activity.buttons three",
    payload: inActivity(() => ({
      ...activity(),
      buttons: [1, 2, 3].map((i) => ({ label: `B${i}`, url: `https://x/${i}` })),
    })),
  });
  steps.push({
    channel,
    name: "activity.buttons a list url",
    payload: inActivity(() => ({ ...activity(), buttons: [{ label: "Watch", url: ["https://x/"] }] })),
  });
  steps.push({ channel, name: "activity.startedAt -0", payload: inActivity(() => ({ ...activity(), startedAt: -0 })) });
  steps.push({
    channel,
    name: "activity.largeImage Map",
    payload: inActivity(() => ({ ...activity(), largeImage: new Map([["a", 1]]) })),
  });
  steps.push(...payloadMatrix("discord_gameState", () => ({}), []));

  const out: unknown[] = [];
  for (const step of steps) {
    setupDiscordIpc({ dolphinManager });
    takeLog();
    frames = [];
    uncaught.splice(0);
    const output: any = await callHandler(handlers, step, encode);
    await new Promise((resolve) => setTimeout(resolve, 30));
    out.push({
      channel: step.channel,
      name: step.name,
      payload: encode(step.payload()),
      ...output,
      frames: [...frames],
      uncaught: uncaught.splice(0),
      log: takeLog(),
    });
    for (const quit of quitting.splice(0)) {
      quit();
    }
    takeLog();
  }
  console.log(JSON.stringify({ zone: process.env.TZ, steps: out }, null, 1));
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
