/* eslint-disable */
// Node's deletes as the launcher's Node (Electron 34's 20.19, libuv 1.46) does them on Windows:
// fs.promises.rm with its options, fs.rm's callback, fs.promises.unlink and fs.promises.rmdir, each
// on a folder of its own holding: a file, a read-only file, a file another program holds open
// (with and without FILE_SHARE_DELETE), folders with files (one with a read-only file, one with a
// held file each way, one with a junction out of it), an empty folder, a missing path, a link to a
// file, a link to a folder and a junction. ppo-dolphin-base's ppo-file-holder is the other program
// (Node cannot open a file without sharing it for delete). Recorded: the answer or String(err),
// code, syscall and path; the folder while the file is still held and after the holder has closed
// it; which files are read-only. Paths are written with the scratch folder as "<tmp>".
// ppo-common's node_fs::rm, unlink_path and rmdir_path must answer the same (tests/port/node_rm.rs).
//
// Made on Windows (links need Developer Mode or the symbolic-link right). Needs the holder built:
//   cd launcher/src-tauri && cargo build -p ppo-dolphin-base --bin ppo-file-holder
// then from launcher/:
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_base/tests/golden/node_rm.golden.ts > src-tauri/crates/dolphin_base/tests/golden/node_rm.json
import { emit } from "./_support";
import { spawn, ChildProcess } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";

const holder = process.env.PPO_FILE_HOLDER ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-file-holder.exe";
const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-node-rm-"));
const scrub = (text: string) => text.split(root).join("<tmp>");

/** Every entry under `dir` by name: a folder as "name/", a link as "name ->", a file as "name: text". */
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
    if (stats.isSymbolicLink()) {
      out.push(`${prefix}${name} ->`);
    } else if (stats.isDirectory()) {
      out.push(`${prefix}${name}/`);
      out.push(...listing(p, `${prefix}${name}/`));
    } else {
      out.push(`${prefix}${name}: ${fs.readFileSync(p, "latin1")}${stats.mode & 0o200 ? "" : " (read-only)"}`);
    }
  }
  return out;
}

/** Makes every file under `dir` writable again, not following links. */
function writable(dir: string) {
  let names: string[];
  try {
    names = fs.readdirSync(dir);
  } catch {
    return;
  }
  for (const name of names) {
    const p = path.join(dir, name);
    const stats = fs.lstatSync(p);
    if (stats.isSymbolicLink()) {
      continue;
    }
    if (stats.isDirectory()) {
      writable(p);
    } else {
      fs.chmodSync(p, 0o666);
    }
  }
}

const setups = [
  "file",
  "read-only file",
  "held file",
  "held file shared for delete",
  "folder with files",
  "folder with a read-only file",
  "folder with a held file",
  "folder with a held file shared for delete",
  "folder with a junction",
  "empty folder",
  "missing",
  "file link",
  "folder link",
  "junction",
] as const;
type Setup = (typeof setups)[number];

type Call = { call: "rm" | "rm callback" | "unlink" | "rmdir"; options?: fs.RmOptions };
const calls: Call[] = [
  { call: "rm" },
  { call: "rm", options: { recursive: true } },
  { call: "rm", options: { force: true } },
  { call: "rm", options: { recursive: true, force: true } },
  { call: "rm", options: { recursive: true, force: true, maxRetries: 2, retryDelay: 10 } },
  { call: "rm callback", options: { recursive: true, force: true } },
  { call: "unlink" },
  { call: "rmdir" },
];

/** Starts the holder on `file` and waits for it to say it holds it (a minute at most). */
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

/** Ends the holder (its standard input closed) and waits for it to exit. */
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

/** Makes the setup in `c`; the path to delete is `c/t`. Answers the holders started. */
async function prepare(c: string, setup: Setup): Promise<ChildProcess[]> {
  const t = path.join(c, "t");
  const outside = path.join(c, "outside");
  fs.mkdirSync(c, { recursive: true });
  const held: ChildProcess[] = [];
  const makeOutside = () => {
    fs.mkdirSync(outside);
    fs.writeFileSync(path.join(outside, "keep.txt"), "keep");
  };
  switch (setup) {
    case "file":
      fs.writeFileSync(t, "f");
      break;
    case "read-only file":
      fs.writeFileSync(t, "r");
      fs.chmodSync(t, 0o444);
      break;
    case "held file":
    case "held file shared for delete":
      fs.writeFileSync(t, "h");
      held.push(await hold(t, setup === "held file" ? "rw" : "rwd"));
      break;
    case "folder with files":
      fs.mkdirSync(path.join(t, "sub"), { recursive: true });
      fs.writeFileSync(path.join(t, "a.txt"), "a");
      fs.writeFileSync(path.join(t, "sub", "b.txt"), "b");
      break;
    case "folder with a read-only file":
      fs.mkdirSync(path.join(t, "sub"), { recursive: true });
      fs.writeFileSync(path.join(t, "sub", "r.txt"), "r");
      fs.chmodSync(path.join(t, "sub", "r.txt"), 0o444);
      break;
    case "folder with a held file":
    case "folder with a held file shared for delete":
      fs.mkdirSync(path.join(t, "sub"), { recursive: true });
      fs.writeFileSync(path.join(t, "sub", "h.txt"), "h");
      held.push(await hold(path.join(t, "sub", "h.txt"), setup === "folder with a held file" ? "rw" : "rwd"));
      break;
    case "folder with a junction":
      makeOutside();
      fs.mkdirSync(path.join(t, "sub"), { recursive: true });
      fs.symlinkSync(outside, path.join(t, "sub", "j"), "junction");
      break;
    case "empty folder":
      fs.mkdirSync(t);
      break;
    case "missing":
      break;
    case "file link":
      makeOutside();
      fs.symlinkSync(path.join(outside, "keep.txt"), t, "file");
      break;
    case "folder link":
      makeOutside();
      fs.symlinkSync(outside, t, "dir");
      break;
    case "junction":
      makeOutside();
      fs.symlinkSync(outside, t, "junction");
      break;
  }
  return held;
}

function call(t: string, { call, options }: Call): Promise<void> {
  switch (call) {
    case "rm":
      return options ? fs.promises.rm(t, options) : fs.promises.rm(t);
    case "rm callback":
      return new Promise((resolve, reject) => fs.rm(t, options ?? {}, (err) => (err ? reject(err) : resolve())));
    case "unlink":
      return fs.promises.unlink(t);
    case "rmdir":
      return fs.promises.rmdir(t);
  }
}

/** The folder once what the delete started has settled (rimraf's other children run on after an error). */
async function settled(c: string): Promise<string[]> {
  let before = listing(c);
  for (let i = 0; i < 50; i++) {
    await new Promise((resolve) => setTimeout(resolve, 20));
    const now = listing(c);
    if (JSON.stringify(now) === JSON.stringify(before)) {
      return now.map(scrub);
    }
    before = now;
  }
  return before.map(scrub);
}

async function main() {
  const out: unknown[] = [];
  let i = 0;
  for (const setup of setups) {
    for (const kase of calls) {
      const c = path.join(root, `c${i++}`);
      const held = await prepare(c, setup);
      let answer: Record<string, unknown>;
      try {
        await call(path.join(c, "t"), kase);
        answer = { result: null };
      } catch (err: any) {
        answer = {
          error: scrub(String(err)),
          code: err?.code ?? null,
          syscall: err?.syscall ?? null,
          path: typeof err?.path === "string" ? scrub(err.path) : null,
        };
      }
      const whileHeld = await settled(c);
      for (const child of held) {
        await release(child);
      }
      const after = listing(c).map(scrub);
      writable(c);
      out.push({ setup, ...kase, ...answer, whileHeld, after });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ cases: out });
}

void main();
