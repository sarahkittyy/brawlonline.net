/* eslint-disable */
// The writes that put a temporary file in place with fs.promises.rename, when something is at the
// target: writeInputDelayRequest (input_delay_handoff.ts), writeRoomRequest (room_handoff.ts),
// closeIfIdle (quit_if_idle.ts), RoomWatchFiles' overlay (room_watch_files.ts, which logs its
// failure) and SnapshotMakers' record (snapshot_makers.ts, its pass logs the failure). Each in a
// folder of its own, with at the target: nothing, a folder with a file in it, a read-only file, a
// file this process holds open (Node opens shared for reading, writing and deleting). libuv's
// rename (MoveFileExW) refuses the last three with EPERM. Recorded: the answer or String(err) and
// err.code, the lines logged, the files left. Paths are written with the scratch folder as "<tmp>",
// a random id as "<id>", a time as "<time>", a duration in ms as "<n>".
// keepSearchGameArt (search_game_art.ts) is not here: it renames only when nothing is at the target.
import { electronStub, emit } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

// room_watch_files.ts logs through electron-log's scope "dolphin/room-watch": kept here.
const logged: string[] = [];
const electronLog = require("electron-log");
const realScope = electronLog.scope.bind(electronLog);
electronLog.scope = (name: string) => {
  const scope = realScope(name);
  for (const level of ["error", "warn", "info", "verbose", "debug"]) {
    scope[level] = (...args: unknown[]) => logged.push(`${level} [${name}] ${args.map(String).join(" ")}`);
  }
  return scope;
};
void electronStub;

const { CREATE_ROOM } = require("../../../../../src/dolphin/hand_off_target");
const { writeInputDelayRequest } = require("../../../../../src/dolphin/input_delay_handoff");
const { closeIfIdle } = require("../../../../../src/dolphin/quit_if_idle");
const { writeRoomRequest } = require("../../../../../src/dolphin/room_handoff");
const { RoomWatchFiles } = require("../../../../../src/dolphin/room_watch_files");
const { SnapshotMakers } = require("../../../../../src/dolphin/snapshot_makers");

const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-rename-errors-"));
const scrub = (text: string) =>
  text
    .split(root)
    .join("<tmp>")
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "<id>")
    .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>")
    .replace(/made in \d+ ms/g, "made in <n> ms");

/** Every file and folder under `dir`, by name: a folder as "name/", a file as "name: text". */
function listing(dir: string, prefix = ""): string[] {
  if (!fs.existsSync(dir)) {
    return [];
  }
  const out: string[] = [];
  for (const name of fs.readdirSync(dir).sort()) {
    const p = path.join(dir, name);
    if (fs.lstatSync(p).isDirectory()) {
      out.push(`${prefix}${name}/`);
      out.push(...listing(p, `${prefix}${name}/`));
    } else {
      out.push(scrub(`${prefix}${name}: ${fs.readFileSync(p, "latin1")}`));
    }
  }
  return out;
}

const setups = ["none", "folder with a file", "read-only", "held"] as const;
type Setup = (typeof setups)[number];

/** What is in the way at `target`. Answers the handles to close. */
function prepare(target: string, setup: Setup): number[] {
  switch (setup) {
    case "none":
      return [];
    case "folder with a file":
      fs.mkdirSync(target);
      fs.writeFileSync(path.join(target, "inside"), "y");
      return [];
    case "read-only":
      fs.writeFileSync(target, "old");
      fs.chmodSync(target, 0o444);
      return [];
    case "held":
      fs.writeFileSync(target, "old");
      return [fs.openSync(target, "r")];
  }
}

const COBALT = { engine: "dolphin", key: "Cobalt:ee8a6422b0cd2077861a51574b09e742", name: "Cobalt X", card: "", boot: "" };

const calls: { call: string; target: string; run: (dir: string) => Promise<unknown> }[] = [
  {
    call: "writeInputDelayRequest",
    target: "input-delay.json",
    run: async (dir) => {
      await writeInputDelayRequest(dir, { inputDelay: 2 });
    },
  },
  {
    call: "writeRoomRequest",
    target: "join-room.json",
    run: async (dir) => {
      await writeRoomRequest(dir, CREATE_ROOM);
    },
  },
  {
    call: "closeIfIdle",
    target: "quit-if-idle.json",
    run: (dir) => closeIfIdle(dir, () => true, { sleep: async () => undefined, answerTimeoutMs: 0 }),
  },
  {
    call: "RoomWatchFiles overlay",
    target: "room-watch-overlay.json",
    run: async (dir) => {
      const files = new RoomWatchFiles({ onlineDir: () => dir, overlay: () => ({ accent: "#3366ff", toasts: [] }), onStatus: () => undefined });
      await files.tick();
    },
  },
  {
    call: "SnapshotMakers record",
    target: "made.json",
    run: async (dir) => {
      const sav = path.join(dir, "snap", "Cobalt.sav");
      const makers = new SnapshotMakers({
        busy: () => false,
        targets: async () => [COBALT],
        inputs: async () => ["save 1"],
        snapshotPath: () => sav,
        make: async () => {
          await fs.promises.mkdir(path.dirname(sav), { recursive: true });
          await fs.promises.writeFile(sav, "sav");
          await fs.promises.writeFile(sav.replace(/\.sav$/, ".json"), "{}");
          return true;
        },
        recordFile: () => path.join(dir, "made.json"),
        log: (message: string) => logged.push(`maker ${message}`),
        idleMs: 0,
        now: () => 0,
      });
      makers.kick();
      await makers.stop();
    },
  },
];

async function main() {
  const out: unknown[] = [];
  let i = 0;
  for (const { call, target, run } of calls) {
    for (const setup of setups) {
      const c = path.join(root, `c${i++}`);
      fs.mkdirSync(c);
      const handles = prepare(path.join(c, target), setup);
      logged.length = 0;
      let answer: Record<string, unknown>;
      try {
        const result = await run(c);
        answer = { result: result === undefined ? null : String(result) };
      } catch (err: any) {
        answer = { error: scrub(String(err)), code: err?.code ?? null };
      }
      handles.forEach((h) => fs.closeSync(h));
      const files = listing(c);
      try {
        fs.chmodSync(path.join(c, target), 0o666);
      } catch {}
      out.push({ call, setup, ...answer, logged: logged.map(scrub), files });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ cases: out });
}

void main();
