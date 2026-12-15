/* eslint-disable */
// pplus_release.ts clearProjectPlusRemoved (rm(file, { force: true })) when removed.json is
// read-only or another program holds it open (with and without FILE_SHARE_DELETE), and
// windows.ts installDolphinOnWindows (rm(Sys, { recursive: true, force: true })) with a held file
// in Sys. The deletes are libuv's: a read-only file is deleted, a file held without delete sharing
// is EBUSY, one held with it is left delete-pending (its folder's rmdir is ENOTEMPTY). The error is
// thrown. ppo-dolphin-base's ppo-file-holder is the other program. Recorded: the answer or
// String(err) and code, the folder while held and after.
//
// Needs the holder built (cargo build -p ppo-dolphin-base --bin ppo-file-holder), then from launcher/:
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/delete_errors.golden.ts > src-tauri/crates/dolphin_install/tests/golden/delete_errors.json
import { spawn, ChildProcess } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";

import { clearProjectPlusRemoved } from "../../../../../src/dolphin/install/pplus_release";
import { installDolphinOnWindows } from "../../../../../src/dolphin/install/windows";

const holder = process.env.PPO_FILE_HOLDER ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-file-holder.exe";
const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-install-delete-errors-"));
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

function writable(dir: string) {
  for (const name of fs.readdirSync(dir)) {
    const p = path.join(dir, name);
    if (fs.lstatSync(p).isDirectory()) {
      writable(p);
    } else {
      fs.chmodSync(p, 0o666);
    }
  }
}

const cases = [
  { call: "clearProjectPlusRemoved", setup: "read-only" },
  { call: "clearProjectPlusRemoved", setup: "held" },
  { call: "clearProjectPlusRemoved", setup: "held shared for delete" },
  { call: "installDolphinOnWindows", setup: "held" },
  { call: "installDolphinOnWindows", setup: "held shared for delete" },
] as const;

async function main() {
  const out: unknown[] = [];
  let i = 0;
  for (const { call, setup } of cases) {
    const dir = path.join(root, `c${i++}`);
    let file: string;
    if (call === "clearProjectPlusRemoved") {
      fs.mkdirSync(dir, { recursive: true });
      file = path.join(dir, "removed.json");
      fs.writeFileSync(file, "{}\n");
      fs.writeFileSync(path.join(dir, "other.txt"), "other");
    } else {
      fs.mkdirSync(path.join(dir, "Sys", "GameSettings"), { recursive: true });
      file = path.join(dir, "Sys", "GameSettings", "RSBE01.ini");
      fs.writeFileSync(file, "ini");
      fs.writeFileSync(path.join(dir, "Sys", "a.txt"), "a");
    }
    const held: ChildProcess[] = [];
    if (setup === "read-only") {
      fs.chmodSync(file, 0o444);
    } else {
      held.push(await hold(file, setup === "held" ? "rw" : "rwd"));
    }
    let answer: Record<string, unknown>;
    const logged: string[] = [];
    try {
      if (call === "clearProjectPlusRemoved") {
        answer = { result: (await clearProjectPlusRemoved(dir)) ?? null };
      } else {
        answer = {
          result:
            (await installDolphinOnWindows({
              assetPath: path.join(dir, "missing.zip"),
              destinationFolder: dir,
              log: (m: string) => logged.push(scrub(m)),
            })) ?? null,
        };
      }
    } catch (err: any) {
      answer = { error: scrub(String(err)), code: err?.code ?? null };
    }
    const whileHeld = listing(dir).map(scrub);
    for (const child of held) {
      await release(child);
    }
    const after = listing(dir).map(scrub);
    writable(dir);
    out.push({ call, setup, ...answer, logged, whileHeld, after });
  }
  fs.rmSync(root, { recursive: true, force: true });
  console.log(JSON.stringify({ cases: out }, null, 1));
}

void main();
