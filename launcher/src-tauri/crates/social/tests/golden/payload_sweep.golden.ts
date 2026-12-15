/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires, no-await-in-loop */
/**
 * The social module's 21 endpoints given payloads of every odd shape (tools/golden/payload_cases.ts), every field each
 * channel reads: setup.ts itself (`setupSocialIpc`) signed out (no session for any uid), the accounts server at a
 * closed port, the chat history and the game's Online folder in a scratch folder. A step of `social_connect` is
 * followed by a `social_disconnect`. Each step has the answer as the bridge sends it (or the rejection's text), the
 * events, the session store's calls (a uid as its `String`), the game's ignore list file and the log's lines. The
 * folder is written "<dir>". For crates/social (tests/golden_payload_sweep.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/payload_sweep.golden.ts > src-tauri/crates/social/tests/golden/payload_sweep.json
 */
import { takeLog } from "../../../replays/tests/golden/_mocks";

import fs from "fs";
import Module from "module";
import path from "path";

import type { PayloadStep } from "../../../../tools/golden/payload_cases";
import { callHandler, KINDS, oddSteps, payloadMatrix } from "../../../../tools/golden/payload_cases";

Object.defineProperty(process, "type", { value: "browser" });
// (A Date's text is in this zone.)
process.env.TZ = "Europe/Stockholm";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\social";
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = fs.mkdtempSync(path.join(SCRATCH, "payload-"));
const onlineDir = path.join(dir, "Online");
fs.mkdirSync(onlineDir);

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const events: [string, unknown][] = [];
const calls: unknown[] = [];
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: { getPath: () => dir },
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

const uidOf = (c: string) => `${c.repeat(8)}-${c.repeat(4)}-4${c.repeat(3)}-8${c.repeat(3)}-${c.repeat(12)}`;
const [ME, BOB] = ["a", "b"].map(uidOf);

const norm = (v: unknown): unknown =>
  JSON.parse(JSON.stringify(v).split(JSON.stringify(dir).slice(1, -1)).join("<dir>"));

async function main() {
  const { encode } = require("../../../../../src/tauri/codec");
  encodeForBridge = encode;
  const setupSocialIpc = require("../../../../../src/social/setup").default;
  setupSocialIpc({
    accountsManager: {
      sessionToken: async (uid: unknown) => {
        calls.push(["sessionToken", String(uid)]);
        return undefined;
      },
    },
    accountsApi: "http://127.0.0.1:9/",
    dolphinManager: { netplayOnlineDir: () => onlineDir },
  });
  await new Promise((resolve) => setTimeout(resolve, 100));
  events.splice(0);
  calls.splice(0);
  takeLog();

  const actions: [string, () => unknown][] = [
    ...KINDS,
    ['"accept"', () => "accept"],
    ['"decline"', () => "decline"],
    ['"cancel"', () => "cancel"],
    ['"remove"', () => "remove"],
    ['["accept"]', () => ["accept"]],
  ];
  const withUid: [string, () => unknown][] = [...KINDS, ["uid", () => BOB], ["[uid]", () => [BOB]]];
  const lines: [string, () => unknown][] = [...KINDS, ['[{ text: "x" }]', () => [{ text: "x", at: "t" }]]];
  const steps: PayloadStep[] = [
    ...payloadMatrix("social_connect", () => ({ uid: ME }), ["uid"], withUid).flatMap((s) => [
      s,
      { channel: "social_disconnect", name: `after ${s.name}`, payload: () => ({}) },
    ]),
    ...payloadMatrix("social_disconnect", () => ({}), []),
    ...payloadMatrix("social_getState", () => ({}), []),
    ...payloadMatrix("social_sendMessage", () => ({ to: BOB, text: "hi" }), ["to", "text"], withUid),
    ...payloadMatrix("social_invite", () => ({ to: BOB }), ["to"], withUid),
    ...payloadMatrix("social_answerInvite", () => ({ id: "inv1", accept: true }), ["id", "accept"]),
    ...payloadMatrix("social_dismissInvite", () => ({ id: "inv1" }), ["id"]),
    ...payloadMatrix("social_setIgnored", () => ({ uid: BOB, ignored: true }), ["uid", "ignored"], withUid),
    ...payloadMatrix("social_sendFriendRequest", () => ({ to: "BOB#2" }), ["to"]),
    ...payloadMatrix("social_friendAction", () => ({ action: "accept", uid: BOB }), ["action"], actions),
    ...payloadMatrix("social_friendAction", () => ({ action: "accept", uid: BOB }), ["uid"], withUid).filter((s) =>
      s.name.startsWith("uid"),
    ),
    ...payloadMatrix("social_dismissRequestPopup", () => ({ uid: BOB }), ["uid"], withUid),
    ...payloadMatrix("social_markRead", () => ({ uid: BOB }), ["uid"], withUid),
    ...payloadMatrix("social_setFeeds", () => ({ want: { rooms: true, live: false } }), ["want"]),
    ...payloadMatrix("social_history", () => ({ uid: BOB, before: null }), ["uid", "before"], withUid),
    ...payloadMatrix("social_conversations", () => ({}), []),
    ...payloadMatrix("social_ignoredPlayers", () => ({}), []),
    ...payloadMatrix("social_sendGlobal", () => ({ text: "hi" }), ["text"]),
    ...payloadMatrix("social_loadOlderGlobal", () => ({}), []),
    ...payloadMatrix("social_deleteGlobal", () => ({ id: 7 }), ["id"]),
    ...payloadMatrix("social_reportGlobal", () => ({ id: 7 }), ["id"]),
    ...payloadMatrix("social_reportDm", () => ({ uid: BOB, lines: [] }), ["uid", "lines"], [...withUid, ...lines]),
    // (Added later: the values payload_cases.ts' KINDS lacked.)
    ...oddSteps("social_connect", () => ({ uid: ME }), ["uid"]).flatMap((s) => [
      s,
      { channel: "social_disconnect", name: `after ${s.name}`, payload: () => ({}) },
    ]),
    ...oddSteps("social_sendMessage", () => ({ to: BOB, text: "hi" }), ["to", "text"]),
    ...oddSteps("social_invite", () => ({ to: BOB }), ["to"]),
    ...oddSteps("social_answerInvite", () => ({ id: "inv1", accept: true }), ["id", "accept"]),
    ...oddSteps("social_dismissInvite", () => ({ id: "inv1" }), ["id"]),
    ...oddSteps("social_setIgnored", () => ({ uid: BOB, ignored: true }), ["uid", "ignored"]),
    ...oddSteps("social_sendFriendRequest", () => ({ to: "BOB#2" }), ["to"]),
    ...oddSteps("social_friendAction", () => ({ action: "accept", uid: BOB }), ["action", "uid"]),
    ...oddSteps("social_dismissRequestPopup", () => ({ uid: BOB }), ["uid"]),
    ...oddSteps("social_markRead", () => ({ uid: BOB }), ["uid"]),
    ...oddSteps("social_setFeeds", () => ({ want: { rooms: true, live: false } }), ["want"]),
    ...oddSteps("social_history", () => ({ uid: BOB, before: null }), ["uid", "before"]),
    ...oddSteps("social_sendGlobal", () => ({ text: "hi" }), ["text"]),
    ...oddSteps("social_deleteGlobal", () => ({ id: 7 }), ["id"]),
    ...oddSteps("social_reportGlobal", () => ({ id: 7 }), ["id"]),
    ...oddSteps("social_reportDm", () => ({ uid: BOB, lines: [] }), ["uid", "lines"]),
  ];
  const hiddenFile = path.join(onlineDir, "chat-hidden.json");
  const out: unknown[] = [];
  for (const step of steps) {
    const output = await callHandler(handlers, step, encode);
    await new Promise((resolve) => setTimeout(resolve, 30));
    out.push(
      norm({
        channel: step.channel,
        name: step.name,
        payload: encode(step.payload()),
        ...output,
        events: events.splice(0),
        calls: calls.splice(0),
        hidden: fs.existsSync(hiddenFile) ? fs.readFileSync(hiddenFile, "utf8") : null,
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: takeLog().filter((line: string) => !line.startsWith("error (ipc)")),
      }),
    );
  }
  console.log(JSON.stringify({ zone: process.env.TZ, steps: out }, null, 1));
  fs.rmSync(dir, { recursive: true, force: true });
  process.exit(0);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
