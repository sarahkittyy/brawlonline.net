/* eslint-disable */
// The single-file deletes of this crate's TypeScript when the file is read-only or another program
// holds it open (with and without FILE_SHARE_DELETE): clearInputDelayRequest
// (input_delay_handoff.ts, unlink, failure ignored), clearRoomRequest (room_handoff.ts, unlink, a
// failure answers false), deletePlayKeyFile (playkey.ts, unlink, thrown) and keepCrashLog
// (crash_log.ts: copyFile, then rm with force of the copies past the kept three, thrown). libuv's
// unlink takes a read-only attribute away and deletes, refuses a file held without delete sharing
// (EBUSY) and leaves one held with it delete-pending (its name stays until the holder closes it).
// ppo-dolphin-base's ppo-file-holder is the other program. Recorded: the answer or String(err) and
// err.code, the folder while the file is held and after. Paths are written with the scratch folder
// as "<tmp>".
//
// Needs the holder built (cargo build -p ppo-dolphin-base --bin ppo-file-holder), then from launcher/:
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_base/tests/golden/delete_errors.golden.ts > src-tauri/crates/dolphin_base/tests/golden/delete_errors.json
import { emit } from "./_support";
import { spawn, ChildProcess } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";

const { clearInputDelayRequest } = require("../../../../../src/dolphin/input_delay_handoff");
const { clearRoomRequest } = require("../../../../../src/dolphin/room_handoff");
const { deletePlayKeyFile } = require("../../../../../src/dolphin/playkey");
const { keepCrashLog } = require("../../../../../src/dolphin/crash_log");

const holder = process.env.PPO_FILE_HOLDER ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-file-holder.exe";
const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-delete-errors-"));
const scrub = (text: string) => text.split(root).join("<tmp>");

/** Every entry under `dir` by name: a folder as "name/", a file as "name: text". */
function listing(dir: string, prefix = ""): string[] {
  let names: string[];
  try {
    names = fs.readdirSync(dir).sort();
  } catch {
    return [];
  }
  const out: string[] = [];
  for (const name of names) {
    const p = path.join(dir, name);
    let stats: fs.Stats;
    try {
      stats = fs.lstatSync(p);
    } catch (err: any) {
      out.push(`${prefix}${name} (${err.code})`);
      continue;
    }
    if (stats.isDirectory()) {
      out.push(`${prefix}${name}/`);
      out.push(...listing(p, `${prefix}${name}/`));
    } else {
      out.push(`${prefix}${name}: ${fs.readFileSync(p, "latin1")}${stats.mode & 0o200 ? "" : " (read-only)"}`);
    }
  }
  return out;
}

function hold(file: string, share: "rw" | "rwd"): Promise<ChildProcess> {
  return new Promise((resolve, reject) => {
    const child = spawn(holder, [file, share], { stdio: ["pipe", "pipe", "inherit"] });
    const timer = setTimeout(() => reject(new Error("the holder did not answer")), 60_000);
    let text = "";
    child.stdout!.on("data", (chunk) => {
      text += chunk;
      if (text.includes("held")) {
        clearTimeout(timer);
        resolve(child);
      }
    });
    child.on("error", (err) => {
      clearTimeout(timer);
      reject(err);
    });
    child.on("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`the holder exited with ${code}`));
    });
  });
}

function release(child: ChildProcess): Promise<void> {
  return new Promise((resolve) => {
    child.removeAllListeners("exit");
    if (child.exitCode !== null) {
      resolve();
      return;
    }
    child.on("exit", () => resolve());
    child.stdin!.end();
  });
}

const setups = ["read-only", "held", "held shared for delete"] as const;

const calls: { call: string; target: string; before?: (dir: string) => void; run: (dir: string) => Promise<unknown> }[] = [
  { call: "clearInputDelayRequest", target: "input-delay.json", run: (dir) => clearInputDelayRequest(dir) },
  { call: "clearRoomRequest", target: "join-room.json", run: (dir) => clearRoomRequest(dir) },
  {
    call: "deletePlayKeyFile",
    target: "user.json",
    run: (dir) => deletePlayKeyFile({ findPlayKey: async () => path.join(dir, "user.json") }),
  },
  {
    call: "keepCrashLog",
    // The oldest of three kept copies: the fourth made drops it.
    target: "crash-2026-10-11-141005.log",
    before: (dir) => {
      fs.writeFileSync(path.join(dir, "dolphin.log"), "run");
      fs.writeFileSync(path.join(dir, "crash-2026-10-11-141105.log"), "b");
      fs.writeFileSync(path.join(dir, "crash-2026-10-11-141205.log"), "c");
    },
    run: (dir) => keepCrashLog(dir, new Date(2026, 9, 11, 14, 13, 5)),
  },
];

async function main() {
  const out: unknown[] = [];
  let i = 0;
  for (const { call, target, before, run } of calls) {
    for (const setup of setups) {
      const dir = path.join(root, `c${i++}`);
      fs.mkdirSync(dir, { recursive: true });
      before?.(dir);
      const file = path.join(dir, target);
      fs.writeFileSync(file, "old");
      const held: ChildProcess[] = [];
      if (setup === "read-only") {
        fs.chmodSync(file, 0o444);
      } else {
        held.push(await hold(file, setup === "held" ? "rw" : "rwd"));
      }
      let answer: Record<string, unknown>;
      try {
        const result = await run(dir);
        answer = { result: result === undefined ? null : typeof result === "string" ? scrub(result) : result };
      } catch (err: any) {
        answer = { error: scrub(String(err)), code: err?.code ?? null };
      }
      const whileHeld = listing(dir).map(scrub);
      for (const child of held) {
        await release(child);
      }
      const after = listing(dir).map(scrub);
      for (const name of fs.readdirSync(dir)) {
        fs.chmodSync(path.join(dir, name), 0o666);
      }
      out.push({ call, setup, ...answer, whileHeld, after });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ cases: out });
}

void main();
