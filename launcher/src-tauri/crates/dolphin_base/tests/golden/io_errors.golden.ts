/* eslint-disable */
// What a failed file call rejects with: Node's error text and code, from the functions that write
// and read the game's files (playkey.ts, input_delay_handoff.ts, room_handoff.ts, quit_if_idle.ts,
// missing_dlls.ts) and from `fs.promises.mkdir(..., { recursive: true })` as render_queue.ts and
// snapshot_makers.ts make their folders. Paths are written with the scratch folder as "<tmp>"
// and a request's random id as "<id>".
import { emit } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { CREATE_ROOM } from "../../../../../src/dolphin/hand_off_target";
import { writeInputDelayRequest } from "../../../../../src/dolphin/input_delay_handoff";
import { findMissingDlls } from "../../../../../src/dolphin/missing_dlls";
import { deletePlayKeyFile, writePlayKeyFile } from "../../../../../src/dolphin/playkey";
import { closeIfIdle } from "../../../../../src/dolphin/quit_if_idle";
import { writeRoomRequest } from "../../../../../src/dolphin/room_handoff";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-io-errors-"));
const at = (...parts: string[]) => path.join(root, ...parts);
const scrub = (text: string) =>
  text.split(root).join("<tmp>").replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<id>");

// A folder where a file is written, a file where a folder is looked into, nothing where a folder is.
fs.mkdirSync(at("folder"));
fs.writeFileSync(at("file"), "x");
fs.mkdirSync(at("online"));
fs.mkdirSync(at("online", "input-delay.json"));
fs.mkdirSync(at("online", "join-room.json"));
fs.mkdirSync(at("online", "quit-if-idle.json"));

const installation = (key: string) => ({ findPlayKey: async () => key }) as any;

type Case = { name: string; arg: string; run: (arg: string) => Promise<unknown> };
const cases: Case[] = [];
const paths = [at("missing", "x.json"), at("folder"), at("file", "x.json")];
for (const p of paths) {
  cases.push({ name: "writePlayKeyFile", arg: p, run: (a) => writePlayKeyFile(installation(a), { uid: "u" } as any) });
}
cases.push({ name: "deletePlayKeyFile", arg: at("folder"), run: (a) => deletePlayKeyFile(installation(a)) });
for (const dir of [at("missing"), at("file"), at("online")]) {
  cases.push({ name: "writeInputDelayRequest", arg: dir, run: (a) => writeInputDelayRequest(a, { inputDelay: 2 }) });
  cases.push({ name: "writeRoomRequest", arg: dir, run: (a) => writeRoomRequest(a, CREATE_ROOM) });
  cases.push({ name: "closeIfIdle", arg: dir, run: (a) => closeIfIdle(a, () => true, { sleep: async () => undefined, answerTimeoutMs: 0 }) });
}
for (const exe of [at("folder"), at("missing.exe"), at("file", "x.exe")]) {
  cases.push({ name: "findMissingDlls", arg: exe, run: (a) => findMissingDlls(a, at("system"), []) });
}
for (const dir of [at("file"), at("file", "a", "b"), at("folder"), at("made", "a", "b"), at("folder", "file")]) {
  cases.push({ name: "mkdir", arg: dir, run: (a) => fs.promises.mkdir(a, { recursive: true }) });
}
fs.writeFileSync(at("folder", "file"), "x");

async function main() {
  const out: unknown[] = [];
  for (const c of cases) {
    try {
      const result = await c.run(c.arg);
      // (mkdir answers the first folder it made.)
      out.push({ name: c.name, arg: scrub(c.arg), result: typeof result === "string" ? scrub(result) : result === undefined ? null : JSON.stringify(result) });
    } catch (err: any) {
      out.push({ name: c.name, arg: scrub(c.arg), error: scrub(String(err)), code: err?.code ?? null });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ cases: out });
}

void main();
