/* eslint-disable */
// Node's file calls that ppo-common's node_fs::rm_sync, unlink_sync, rmdir_sync, copy_file and
// copy_file_sync and write_file_atomic stand for, as the launcher's Node (Electron 34's 20.19,
// libuv 1.46) makes them on Windows (tests/node_fs_calls.rs must answer the same):
// - fs.rmSync (five sets of options), fs.unlinkSync and fs.rmdirSync on a file, a read-only file, a
//   file another program holds open (with and without FILE_SHARE_DELETE), folders with files (one
//   with a read-only file, one with a held file each way, one with a junction out of it), an empty
//   folder, a missing path, a link to a file, a link to a folder and a junction;
// - fs.promises.copyFile and fs.copyFileSync (mode 0 and COPYFILE_EXCL) onto nothing, a file, a
//   read-only file, a held file each way, a folder, a missing folder, from a missing file, and a
//   file onto itself;
// - write-file-atomic (3.0.3, electron-settings' writer) writeFile and writeFile.sync onto the
//   same targets.
// ppo-dolphin-base's ppo-file-holder is the other program (Node cannot open a file without sharing
// it for delete). Recorded: the answer or String(err), code, syscall, path and dest; the folder
// while the file is still held and after the holder has closed it. Paths are written with the
// scratch folder as "<tmp>", write-file-atomic's temporary number as "<n>".
//
// Made on Windows (links need Developer Mode or the symbolic-link right). Needs the holder built:
//   cd launcher/src-tauri && cargo build -p ppo-dolphin-base --bin ppo-file-holder
// then from launcher/:
//   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/node_fs_calls.golden.ts > src-tauri/crates/common/tests/golden/node_fs_calls.json
import { spawn, ChildProcess } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";
import writeFileAtomic from "write-file-atomic";

import { printGolden } from "./_lines";

const holder = process.env.PPO_FILE_HOLDER ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-file-holder.exe";
const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-node-fs-calls-"));
const scrub = (text: string) =>
  text
    .split(root)
    .join("<tmp>")
    .replace(/(t|Settings)\.\d+/g, "$1.<n>");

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
      out.push(scrub(`${prefix}${name} (${err.code})`));
      continue;
    }
    if (stats.isSymbolicLink()) {
      out.push(`${prefix}${name} ->`);
    } else if (stats.isDirectory()) {
      out.push(`${prefix}${name}/`);
      out.push(...listing(p, `${prefix}${name}/`));
    } else {
      out.push(scrub(`${prefix}${name}: ${fs.readFileSync(p, "latin1")}${stats.mode & 0o200 ? "" : " (read-only)"}`));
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

function answerOf(err: any): Record<string, unknown> {
  return {
    error: scrub(String(err)),
    code: err?.code ?? null,
    syscall: err?.syscall ?? null,
    path: typeof err?.path === "string" ? scrub(err.path) : null,
    dest: typeof err?.dest === "string" ? scrub(err.dest) : null,
  };
}

// --- deletes ---------------------------------------------------------------------------------

const deleteSetups = [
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
type DeleteSetup = (typeof deleteSetups)[number];

type DeleteCall = { call: "rmSync" | "unlinkSync" | "rmdirSync"; options?: fs.RmOptions };
const deleteCalls: DeleteCall[] = [
  { call: "rmSync" },
  { call: "rmSync", options: { recursive: true } },
  { call: "rmSync", options: { force: true } },
  { call: "rmSync", options: { recursive: true, force: true } },
  { call: "rmSync", options: { recursive: true, force: true, maxRetries: 2, retryDelay: 10 } },
  { call: "unlinkSync" },
  { call: "rmdirSync" },
];

/** Makes the setup in `c`; the path to delete is `c/t`. Answers the holders started. */
async function prepareDelete(c: string, setup: DeleteSetup): Promise<ChildProcess[]> {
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

function callDelete(t: string, { call, options }: DeleteCall): void {
  switch (call) {
    case "rmSync":
      return options ? fs.rmSync(t, options) : fs.rmSync(t);
    case "unlinkSync":
      return fs.unlinkSync(t);
    case "rmdirSync":
      return fs.rmdirSync(t);
  }
}

// --- copies and atomic writes ----------------------------------------------------------------

const targetSetups = [
  "nothing",
  "file",
  "read-only file",
  "held file",
  "held file shared for delete",
  "folder",
  "missing folder",
] as const;
type TargetSetup = (typeof targetSetups)[number];

/** The source `c/s` and, as asked, something at the target `c/t` (or `c/missing/t`). */
async function prepareTarget(c: string, setup: TargetSetup): Promise<{ t: string; held: ChildProcess[] }> {
  fs.mkdirSync(c, { recursive: true });
  fs.writeFileSync(path.join(c, "s"), "source");
  const t = path.join(c, "t");
  const held: ChildProcess[] = [];
  switch (setup) {
    case "nothing":
      break;
    case "file":
      fs.writeFileSync(t, "old");
      break;
    case "read-only file":
      fs.writeFileSync(t, "old");
      fs.chmodSync(t, 0o444);
      break;
    case "held file":
    case "held file shared for delete":
      fs.writeFileSync(t, "old");
      held.push(await hold(t, setup === "held file" ? "rw" : "rwd"));
      break;
    case "folder":
      fs.mkdirSync(t);
      fs.writeFileSync(path.join(t, "in.txt"), "in");
      break;
    case "missing folder":
      return { t: path.join(c, "missing", "t"), held };
  }
  return { t, held };
}

type CopyCall = { call: "copyFile" | "copyFileSync"; mode: number };
const copyCalls: CopyCall[] = [
  { call: "copyFile", mode: 0 },
  { call: "copyFile", mode: fs.constants.COPYFILE_EXCL },
  { call: "copyFile", mode: fs.constants.COPYFILE_FICLONE_FORCE },
  { call: "copyFileSync", mode: 0 },
  { call: "copyFileSync", mode: fs.constants.COPYFILE_EXCL },
];

type AtomicCall = { call: "writeFileAtomic" | "writeFileAtomic.sync"; data: string | null };
const atomicCalls: AtomicCall[] = [
  { call: "writeFileAtomic", data: "new é" },
  { call: "writeFileAtomic.sync", data: "new é" },
  { call: "writeFileAtomic", data: null },
];

async function main() {
  const deletes: unknown[] = [];
  const copies: unknown[] = [];
  const atomic: unknown[] = [];
  let i = 0;
  for (const setup of deleteSetups) {
    for (const kase of deleteCalls) {
      const c = path.join(root, `c${i++}`);
      const held = await prepareDelete(c, setup);
      let answer: Record<string, unknown>;
      try {
        callDelete(path.join(c, "t"), kase);
        answer = { result: null };
      } catch (err: any) {
        answer = answerOf(err);
      }
      const whileHeld = listing(c);
      for (const child of held) {
        await release(child);
      }
      const after = listing(c);
      writable(c);
      deletes.push({ setup, ...kase, ...answer, whileHeld, after });
    }
  }
  for (const setup of targetSetups) {
    for (const kase of copyCalls) {
      const c = path.join(root, `c${i++}`);
      const { t, held } = await prepareTarget(c, setup);
      let answer: Record<string, unknown>;
      try {
        if (kase.call === "copyFile") {
          await fs.promises.copyFile(path.join(c, "s"), t, kase.mode);
        } else {
          fs.copyFileSync(path.join(c, "s"), t, kase.mode);
        }
        answer = { result: null };
      } catch (err: any) {
        answer = answerOf(err);
      }
      const whileHeld = listing(c);
      for (const child of held) {
        await release(child);
      }
      const after = listing(c);
      writable(c);
      copies.push({ setup, ...kase, ...answer, whileHeld, after });
    }
    for (const kase of atomicCalls) {
      const c = path.join(root, `c${i++}`);
      const { t, held } = await prepareTarget(c, setup);
      let answer: Record<string, unknown>;
      try {
        const data = kase.data ?? undefined;
        if (kase.call === "writeFileAtomic") {
          await writeFileAtomic(t, data as any);
        } else {
          writeFileAtomic.sync(t, data as any);
        }
        answer = { result: null };
      } catch (err: any) {
        answer = answerOf(err);
      }
      const whileHeld = listing(c);
      for (const child of held) {
        await release(child);
      }
      const after = listing(c);
      writable(c);
      atomic.push({ setup, ...kase, ...answer, whileHeld, after });
    }
  }
  // Copies that the targets above do not make: from a missing file, a file onto itself.
  for (const kase of copyCalls) {
    for (const setup of ["missing source", "same file"]) {
      const c = path.join(root, `c${i++}`);
      fs.mkdirSync(c, { recursive: true });
      fs.writeFileSync(path.join(c, "s"), "source");
      const src = setup === "missing source" ? path.join(c, "none") : path.join(c, "s");
      const t = setup === "missing source" ? path.join(c, "t") : path.join(c, "s");
      let answer: Record<string, unknown>;
      try {
        if (kase.call === "copyFile") {
          await fs.promises.copyFile(src, t, kase.mode);
        } else {
          fs.copyFileSync(src, t, kase.mode);
        }
        answer = { result: null };
      } catch (err: any) {
        answer = answerOf(err);
      }
      const after = listing(c);
      copies.push({ setup, ...kase, ...answer, whileHeld: after, after });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  printGolden({ deletes, copies, atomic });
}

void main();
