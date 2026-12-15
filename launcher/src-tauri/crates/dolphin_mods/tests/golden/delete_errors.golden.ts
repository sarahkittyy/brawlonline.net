/* eslint-disable */
// template_saves.ts clearTemplateSeededSaves when a file of a build's store is read-only or another
// program holds it open (with and without FILE_SHARE_DELETE): its rm(store, { recursive: true,
// force: true }) is libuv's (a read-only file is deleted; a file held without delete sharing is
// EBUSY; one held with it is left delete-pending, its folders stay and the delete fails with EPERM
// at its lstat), and its error is thrown. ppo-dolphin-base's ppo-file-holder is the other program.
// Recorded: the answer or String(err) and code, the Saves folder while held and after.
//
// Needs the holder built (cargo build -p ppo-dolphin-base --bin ppo-file-holder), then from launcher/:
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/delete_errors.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/delete_errors.json
import { spawn, ChildProcess } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";

import { clearTemplateSeededSaves } from "../../../../../src/dolphin/mods/template_saves";

const holder = process.env.PPO_FILE_HOLDER ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-file-holder.exe";
const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-mods-delete-errors-"));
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
    if (name === ".pplus-template-saves-cleared") {
      out.push(`${prefix}${name}`);
      continue;
    }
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

const setups = ["read-only", "held", "held shared for delete"] as const;

async function main() {
  const out: unknown[] = [];
  let i = 0;
  for (const setup of setups) {
    const user = path.join(root, `c${i++}`);
    const save = path.join(user, "Saves", "0123456789abcdef", "title", "00010000", "52534245", "data");
    fs.mkdirSync(save, { recursive: true });
    const file = path.join(save, "banner.bin");
    fs.writeFileSync(file, "banner");
    fs.writeFileSync(path.join(save, "rsbe.dat"), "save");
    const held: ChildProcess[] = [];
    if (setup === "read-only") {
      fs.chmodSync(file, 0o444);
    } else {
      held.push(await hold(file, setup === "held" ? "rw" : "rwd"));
    }
    let answer: Record<string, unknown>;
    const logged: string[] = [];
    try {
      answer = { result: await clearTemplateSeededSaves(user, (m: string) => logged.push(m)) };
    } catch (err: any) {
      answer = { error: scrub(String(err)), code: err?.code ?? null };
    }
    const whileHeld = listing(path.join(user, "Saves")).map(scrub);
    for (const child of held) {
      await release(child);
    }
    const after = listing(path.join(user, "Saves")).map(scrub);
    writable(user);
    out.push({ setup, ...answer, logged, whileHeld, after });
  }
  fs.rmSync(root, { recursive: true, force: true });
  console.log(JSON.stringify({ cases: out }, null, 1));
}

void main();
