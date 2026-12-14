/* eslint-disable */
// How Node's child_process (the launcher's Electron: Node 20, libuv 1.46) starts a program on
// Windows, seen from the program: its raw command line, its environment block's names in their
// order, its working folder, its start-up information and its standard handles (the crate's
// ppo-spawn-probe records them), and what the launcher gets back (output, exit). The Rust test
// (tests/port/node_spawn.rs) starts the same probe with `node_spawn::spawn` and the same cases.
//
// Made on Windows. Needs the probe built first:
//   cd launcher/src-tauri && cargo build -p ppo-dolphin-base --bin ppo-spawn-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_base/tests/golden/spawn.golden.ts > src-tauri/crates/dolphin_base/tests/golden/spawn.json
import { emit } from "./_support";
import { execFile, spawn } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";

const PROBE =
  process.env.PPO_SPAWN_PROBE ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-spawn-probe.exe";
const scratch = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "spawn-"));

// The probe in a folder without spaces, and in one with spaces and other letters.
const programs: Record<string, string> = {
  plain: path.join(scratch, "plain", "ppo-spawn-probe.exe"),
  spaced: path.join(scratch, "with space", "pröbe 漢字.exe"),
  // Without its ending: libuv looks for "<name>.com", then "<name>.exe".
  noext: path.join(scratch, "plain", "ppo-spawn-probe"),
  missing: path.join(scratch, "plain", "nothing here.exe"),
};
for (const file of [programs.plain, programs.spaced]) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.copyFileSync(PROBE, file);
}

type Case = {
  name: string;
  program: keyof typeof programs;
  args: string[];
  /** The `env` object (PPO_PROBE_OUT is added last); none: process.env (with PPO_PROBE_OUT set). */
  env?: [string, string][];
  /** Relative to the scratch folder. */
  cwd?: string;
  stdio?: "pipe" | "ignore";
  detached?: boolean;
  windowsHide?: boolean;
  windowsVerbatimArguments?: boolean;
  /** Started with execFile (no options but env), not spawn. */
  execFile?: boolean;
  /** Ended with child.kill() once it has written its file. */
  kill?: boolean;
};

const base: [string, string][] = [
  ["PPO_PROBE_STDOUT", "out é"],
  ["PPO_PROBE_STDERR", "err"],
  ["PPO_PROBE_EXIT", "3"],
];
const awkward = [
  "plain",
  "two words",
  "",
  'a"quote',
  'a\\"b',
  "trailing\\",
  "trailing space\\",
  "back\\\\slashes",
  "tab\there",
  '"',
  '\\\\"',
  "ünïcödé 漢字 🎮",
  "-u",
  "C:\\Users\\Some One\\Brawl Online\\netplay\\User",
];

const cases: Case[] = [
  { name: "no arguments", program: "plain", args: [], env: base },
  { name: "awkward arguments", program: "plain", args: awkward, env: base },
  { name: "a program path with spaces", program: "spaced", args: awkward, env: base },
  { name: "a program without its ending", program: "noext", args: ["x y"], env: base },
  { name: "verbatim arguments", program: "spaced", args: ['"quoted"', "two words", ""], env: base, windowsVerbatimArguments: true },
  { name: "hidden", program: "plain", args: ["-b"], env: base, windowsHide: true },
  { name: "detached", program: "plain", args: [], env: base, detached: true },
  { name: "hidden and detached", program: "plain", args: [], env: base, detached: true, windowsHide: true },
  { name: "output ignored", program: "plain", args: [], env: base, stdio: "ignore" },
  { name: "output ignored, hidden", program: "plain", args: [], env: base, stdio: "ignore", windowsHide: true },
  { name: "a working folder", program: "plain", args: [], env: base, cwd: "with space" },
  {
    name: "names in any case and order",
    program: "plain",
    args: [],
    env: [
      ["zeta", "1"],
      ["Alpha", "2"],
      ["ALPHA", "3"],
      ["alpha", "4"],
      ["PPO_PROBE_b", "5"],
      ["ppo_probe_B", "6"],
      ["_under", "7"],
      ["Ω", "8"],
      ["é", "9"],
      ["E", "10"],
      ["path", "C:\\nowhere"],
      ["SystemRoot", "C:\\Windows"],
      ...base,
    ],
  },
  { name: "the launcher's environment", program: "plain", args: ["a b"] },
  { name: "execFile", program: "spaced", args: ["a b", ""], env: base, execFile: true },
  { name: "killed", program: "plain", args: [], env: [...base, ["PPO_PROBE_LINGER", "50000"]], kill: true },
  { name: "a program that is not there", program: "missing", args: [], env: base },
  { name: "a working folder that is not there", program: "plain", args: [], env: base, cwd: "no such folder" },
];

const mask = (text: string) =>
  text
    .split(scratch)
    .join("<dir>")
    .split(process.cwd())
    .join("<own>")
    .replace(/\\uv\\[0-9A-F]{16}-\d+/g, "\\uv\\<id>");

const maskAll = (v: any): any =>
  typeof v === "string"
    ? mask(v)
    : Array.isArray(v)
    ? v.map(maskAll)
    : v && typeof v === "object"
    ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, maskAll(x)]))
    : v;

const REQUIRED = ["HOMEDRIVE", "HOMEPATH", "LOGONSERVER", "PATH", "SYSTEMDRIVE", "SYSTEMROOT", "TEMP", "USERDOMAIN", "USERNAME", "USERPROFILE", "WINDIR"];

async function run(c: Case, i: number) {
  const out = path.join(scratch, `out-${i}.json`);
  fs.rmSync(out, { force: true });
  const file = programs[c.program];
  let env: Record<string, string> | undefined;
  if (c.env) {
    env = {};
    for (const [k, v] of c.env) {
      env[k] = v;
    }
    env.PPO_PROBE_OUT = out;
  } else {
    process.env.PPO_PROBE_OUT = out;
  }
  const options: any = { env, ...(c.cwd ? { cwd: path.join(scratch, c.cwd) } : {}) };
  if (c.stdio) options.stdio = c.stdio;
  if (c.detached) options.detached = true;
  if (c.windowsHide) options.windowsHide = true;
  if (c.windowsVerbatimArguments) options.windowsVerbatimArguments = true;
  const result: any = await new Promise((resolve) => {
    const child = c.execFile ? execFile(file, c.args, { env }) : spawn(file, c.args, options);
    let stdout = "";
    let stderr = "";
    child.stdout?.on("data", (d) => (stdout += d.toString()));
    child.stderr?.on("data", (d) => (stderr += d.toString()));
    let error: string | null = null;
    child.on("error", (err: any) => {
      error = err.code;
      resolve({ error });
    });
    child.on("close", (code, signal) => resolve({ code, signal, stdout, stderr }));
    if (c.kill) {
      const started = Date.now();
      const wait = () => {
        if (fs.existsSync(out) || Date.now() - started > 60_000) {
          child.kill();
        } else {
          setTimeout(wait, 25);
        }
      };
      wait();
    }
  });
  delete process.env.PPO_PROBE_OUT;
  let seen: any = null;
  if (fs.existsSync(out)) {
    seen = JSON.parse(fs.readFileSync(out, "utf8"));
    if (!c.env) {
      // Only names both launchers' environments have: the probe's own and libuv's required ones, in
      // upper case (the case of the launcher's own names is the shell's that started it).
      seen.env = seen.env
        .filter((e: string[]) => e[0].toUpperCase().startsWith("PPO_PROBE") || REQUIRED.includes(e[0].toUpperCase()))
        .map((e: string[]) => [e[0].toUpperCase(), ...e.slice(1)]);
    }
    seen = maskAll(seen);
  }
  return { ...c, result, seen };
}

(async () => {
  const runs = [];
  for (const [i, c] of cases.entries()) {
    runs.push(await run(c, i));
  }
  fs.rmSync(scratch, { recursive: true, force: true });
  emit({ runs });
})();
