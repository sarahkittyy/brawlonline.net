/* eslint-disable */
// What the file writers that other modules call reject with when a file call fails: IniFile.save
// (config/ini_file.ts), the four writers of config/config.ts that save through it, and
// utils/remove_tree.ts and utils/move_tree.ts as render_queue.ts and dolphin_tool.ts call them. Each
// case gets a folder of its own with something in the way: a read-only file, a folder in the file's
// place, a missing parent, a parent that is a file, a file another handle holds open. Recorded: the
// answer or String(err) and err.code, the lines moveTree logs, and what is left in the folder.
// Paths are written with the scratch folder as "<tmp>", a save's temporary file's process id and
// count as "<pid>-<n>".
import { emit } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { addGamePath, setChatKey, setDefaultIso, setOnlineSettings } from "../../../../../src/dolphin/config/config";
import { IniFile } from "../../../../../src/dolphin/config/ini_file";
import { moveTree } from "../../../../../src/utils/move_tree";
import { removeTree } from "../../../../../src/utils/remove_tree";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-save-errors-"));
const scrub = (text: string) =>
  text
    .split(root)
    .join("<tmp>")
    .replace(/\.\d+-\d+\.tmp/g, ".<pid>-<n>.tmp");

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
      out.push(`${prefix}${name}: ${scrub(fs.readFileSync(p, "latin1"))}`);
    }
  }
  return out;
}

/** What is in the way: made in the case's folder `c` before the call. Answers the handles to close. */
type Setup = "none" | "read-only" | "folder" | "folder with a file" | "parent missing" | "parent is a file" | "held" | "held for writing";
const setups: Setup[] = ["none", "read-only", "folder", "folder with a file", "parent missing", "parent is a file", "held", "held for writing"];

/** The ini file of a case: Dolphin.ini in `c`, or under a missing folder or a file. */
function iniPath(c: string, setup: Setup): string {
  if (setup === "parent missing") {
    return path.join(c, "missing", "Config", "Dolphin.ini");
  }
  if (setup === "parent is a file") {
    return path.join(c, "file", "Dolphin.ini");
  }
  return path.join(c, "Dolphin.ini");
}

function prepare(c: string, target: string, setup: Setup): number[] {
  fs.mkdirSync(c, { recursive: true });
  const handles: number[] = [];
  switch (setup) {
    case "none":
    case "parent missing":
      break;
    case "parent is a file":
      fs.writeFileSync(path.join(c, "file"), "x");
      break;
    case "folder":
      fs.mkdirSync(target);
      break;
    case "folder with a file":
      fs.mkdirSync(target);
      fs.writeFileSync(path.join(target, "inside"), "y");
      break;
    case "read-only":
      fs.writeFileSync(target, "[General]\nA = 1\n");
      fs.chmodSync(target, 0o444);
      break;
    case "held":
    case "held for writing":
      fs.writeFileSync(target, "[General]\nA = 1\n");
      handles.push(fs.openSync(target, setup === "held" ? "r" : "r+"));
      break;
  }
  return handles;
}

type Case = { call: string; setup: Setup; option?: boolean };
const cases: Case[] = [];
for (const setup of setups) {
  cases.push({ call: "save", setup });
}
for (const call of ["addGamePath", "setDefaultIso", "setOnlineSettings", "setChatKey"]) {
  for (const setup of ["read-only", "folder", "parent is a file", "held"] as Setup[]) {
    cases.push({ call, setup });
  }
}
// removeTree of a folder `c/tree` with something in it.
for (const setup of ["none", "read-only", "held", "held for writing", "parent is a file", "folder"] as Setup[]) {
  cases.push({ call: "removeTree", setup });
}
// moveTree of a file `c/a.part` onto `c/a` (render_queue.ts), with and without copyFallback, and
// of a folder onto a folder.
for (const option of [false, true]) {
  for (const setup of ["none", "read-only", "folder", "folder with a file", "parent missing", "held", "held for writing"] as Setup[]) {
    cases.push({ call: "moveTree", setup, option });
  }
  cases.push({ call: "moveTree from missing", setup: "none", option });
  cases.push({ call: "moveTree folder", setup: "folder with a file", option });
  cases.push({ call: "moveTree folder", setup: "held", option });
}

async function run(c: string, kase: Case, logged: string[]): Promise<unknown> {
  const { call, setup } = kase;
  if (call === "removeTree") {
    const tree = setup === "parent is a file" ? path.join(c, "file", "tree") : path.join(c, "tree");
    fs.mkdirSync(c, { recursive: true });
    if (setup === "parent is a file") {
      fs.writeFileSync(path.join(c, "file"), "x");
    } else {
      fs.mkdirSync(path.join(tree, "sub"), { recursive: true });
      const handles = prepare(c, path.join(tree, "sub", "file"), setup === "none" ? "none" : setup);
      if (setup === "none") {
        fs.writeFileSync(path.join(tree, "sub", "file"), "z");
      }
      try {
        return await removeTree(tree, { tries: 2, delayMs: 10 });
      } finally {
        handles.forEach((h) => fs.closeSync(h));
      }
    }
    return removeTree(tree, { tries: 2, delayMs: 10 });
  }
  if (call.startsWith("moveTree")) {
    const options = { tries: 2, delayMs: 10, copyFallback: kase.option, log: (m: string) => logged.push(scrub(m)) };
    if (call === "moveTree folder") {
      // A folder onto a folder that has a file; or a folder with a file held open onto nothing.
      const from = path.join(c, "from");
      fs.mkdirSync(path.join(from, "sub"), { recursive: true });
      fs.writeFileSync(path.join(from, "sub", "f"), "moved");
      const to = path.join(c, "to");
      const handles = setup === "held" ? prepare(c, path.join(from, "sub", "f"), "held") : prepare(c, to, setup);
      try {
        return await moveTree(from, to, options);
      } finally {
        handles.forEach((h) => fs.closeSync(h));
      }
    }
    const from = path.join(c, "a.part");
    const to = setup === "parent missing" ? path.join(c, "missing", "a") : path.join(c, "a");
    const handles = prepare(c, to, setup);
    if (call !== "moveTree from missing") {
      fs.writeFileSync(from, "video");
    }
    try {
      return await moveTree(from, to, options);
    } finally {
      handles.forEach((h) => fs.closeSync(h));
    }
  }
  const file = iniPath(c, setup);
  const handles = prepare(c, file, setup);
  try {
    const ini = await IniFile.init(file);
    switch (call) {
      case "save":
        ini.getOrCreateSection("General").set("B", "2");
        return await ini.save();
      case "addGamePath":
        return await addGamePath(ini, "C:\\Games");
      case "setDefaultIso":
        return await setDefaultIso(ini, "C:\\Games\\Brawl.iso");
      case "setOnlineSettings":
        return await setOnlineSettings(ini, {});
      case "setChatKey":
        return await setChatKey(ini, "`SLASH`");
    }
    throw new Error(`no call ${call}`);
  } finally {
    handles.forEach((h) => fs.closeSync(h));
  }
}

/** Makes everything under `dir` writable again (a read-only file stays so after the call). */
function writable(dir: string) {
  if (!fs.existsSync(dir)) {
    return;
  }
  for (const name of fs.readdirSync(dir)) {
    const p = path.join(dir, name);
    if (fs.lstatSync(p).isDirectory()) {
      writable(p);
    } else {
      fs.chmodSync(p, 0o666);
    }
  }
}

async function main() {
  const out: unknown[] = [];
  for (const [i, kase] of cases.entries()) {
    const c = path.join(root, `c${i}`);
    const logged: string[] = [];
    let answer: Record<string, unknown>;
    try {
      const result = await run(c, kase, logged);
      answer = { result: result === undefined ? null : String(result) };
    } catch (err: any) {
      answer = { error: scrub(String(err)), code: err?.code ?? null };
    }
    const readOnly = fs.existsSync(c) ? listing(c).filter((entry) => !entry.endsWith("/") && !(fs.statSync(path.join(c, entry.split(": ")[0])).mode & 0o200)) : [];
    writable(c);
    out.push({ ...kase, ...answer, logged, files: listing(c), readOnly: readOnly.map((entry) => entry.split(": ")[0]) });
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ cases: out });
}

void main();
