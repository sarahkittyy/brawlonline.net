/* eslint-disable */
// How Node 20's child_process (the launcher's Electron 34: Node 20, libuv 1.46) starts a program on
// Windows and what execFile gives back, seen from the stand-in program (node_probe/main.rs: its raw
// command line, environment block, working folder, start-up information, standard handles,
// console and job) and from the caller (output, exit, the error object field by field, what is
// thrown). tests/node_exec.rs runs the same cases through node_spawn and node_exec.
//
// Made on Windows, under Electron as Node (run.js). Build the probe first:
//   cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/node_exec.golden.ts > src-tauri/crates/common/tests/golden/node_exec.json
import { execFile, spawn } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";
import { install, maskText, normalize, parentEnv, takeSeen, waitSeen } from "./_probe";

// cmd.exe gives its children PROMPT=$P$G when its own environment has none; a shell's child then has a
// name its parent lacks. Have it here, so that the file is the same from any shell (the test does too).
if (process.platform === "win32" && process.env.PROMPT === undefined) {
  process.env.PROMPT = "$P$G";
}

const scratch = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "exec-"));
const masks: [string, string][] = [
  [scratch, "<dir>"],
  [process.cwd(), "<own>"],
];

const programs: Record<string, string> = {
  plain: path.join(scratch, "plain", "probe.exe"),
  spaced: path.join(scratch, "with space", "pröbe 漢字.exe"),
  missing: path.join(scratch, "plain", "nothing here.exe"),
  batch: path.join(scratch, "plain", "tool.bat"),
};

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
  "C:\\Users\\Some One\\Brawl Online\\netplay\\User",
];

type Case = {
  name: string;
  how: "spawn" | "execFile";
  program: keyof typeof programs;
  args: string[];
  /** The probe's .cfg. */
  config?: [string, string][];
  /** The env object; none: process.env. */
  env?: [string, string][];
  /** Relative to the scratch folder. */
  cwd?: string;
  stdio?: string | string[];
  detached?: boolean;
  windowsHide?: boolean;
  windowsVerbatimArguments?: boolean;
  shell?: boolean;
  timeout?: number;
  killSignal?: string;
  maxBuffer?: number;
  encoding?: string;
  /** Ended with child.kill(<this>) once it has written what it saw. */
  kill?: string;
  /** Aborted (AbortController) once it has written what it saw. */
  abort?: boolean;
};

const out = (text: string): [string, string][] => [["stdout", text]];
const linger: [string, string] = ["linger", "60000"];
/** What it saw written first: a case that ends it as soon as it prints. */
const first: [string, string] = ["seenFirst", "1"];

const cases: Case[] = [
  { name: "no arguments", how: "spawn", program: "plain", args: [] },
  { name: "awkward arguments", how: "spawn", program: "plain", args: awkward },
  { name: "a program path with spaces", how: "spawn", program: "spaced", args: awkward },
  { name: "verbatim arguments", how: "spawn", program: "spaced", args: ['"quoted"', "two words", ""], windowsVerbatimArguments: true },
  {
    name: "names in any case and order",
    how: "spawn",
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
    ],
  },
  { name: "an empty env", how: "spawn", program: "plain", args: [], env: [] },
  { name: "the launcher's environment and one more", how: "spawn", program: "plain", args: ["a b"], env: [["PPO_PROBE_MORE", "1"]] },
  { name: "hidden", how: "spawn", program: "plain", args: [], windowsHide: true },
  { name: "detached", how: "spawn", program: "plain", args: [], detached: true, stdio: "ignore" },
  { name: "detached and hidden", how: "spawn", program: "plain", args: [], detached: true, windowsHide: true, stdio: "ignore" },
  { name: "output ignored", how: "spawn", program: "plain", args: [], stdio: "ignore" },
  { name: "only stdout piped", how: "spawn", program: "plain", args: [], stdio: ["ignore", "pipe", "ignore"], config: out("só") },
  { name: "a working folder", how: "spawn", program: "plain", args: [], cwd: "with space" },
  { name: "a program that is not there", how: "spawn", program: "missing", args: ["x"] },
  { name: "a working folder that is not there", how: "spawn", program: "plain", args: [], cwd: "no such folder" },
  { name: "killed", how: "spawn", program: "plain", args: [], config: [linger], kill: "SIGTERM" },
  { name: "killed with SIGKILL", how: "spawn", program: "plain", args: [], config: [linger], kill: "SIGKILL" },
  { name: "a batch file", how: "spawn", program: "batch", args: [] },
  {
    name: "execFile: output and success",
    how: "execFile",
    program: "spaced",
    args: ["a b", ""],
    config: [["stdout", "out é 漢字 🎮\\r\\n"], ["stderr", "err \\xff end"]],
  },
  { name: "execFile: an exit code", how: "execFile", program: "plain", args: ["x", "y z"], config: [["stderr", "it failed\\n"], ["exit", "3"]] },
  { name: "execFile: a large exit code", how: "execFile", program: "plain", args: [], config: [["exit", "-1073741819"]] },
  { name: "execFile: hidden", how: "execFile", program: "plain", args: [], windowsHide: true },
  {
    name: "execFile: stdout past maxBuffer, cut in a character",
    how: "execFile",
    program: "plain",
    args: [],
    maxBuffer: 10,
    config: [["stdout", "abcdefghi€xyz"], linger, first],
  },
  { name: "execFile: stderr past maxBuffer", how: "execFile", program: "plain", args: ["q"], maxBuffer: 4, config: [["stderr", "123456"], linger, first] },
  {
    name: "execFile: stdout past the default maxBuffer",
    how: "execFile",
    program: "plain",
    args: [],
    config: [["repeat", "0123456789abcdef"], ["repeatCount", "200000"], linger, first],
  },
  { name: "execFile: past its timeout", how: "execFile", program: "plain", args: ["t"], timeout: 1500, config: [["stderr", "so far"], linger] },
  { name: "execFile: past its timeout, SIGKILL", how: "execFile", program: "plain", args: [], timeout: 1500, killSignal: "SIGKILL", config: [linger] },
  { name: "execFile: as bytes", how: "execFile", program: "plain", args: [], encoding: "buffer", config: [["stdout", "a\\xffb"], ["exit", "1"]] },
  { name: "execFile: aborted", how: "execFile", program: "plain", args: ["a"], abort: true, config: [["stdout", "before"], linger] },
  { name: "execFile: a program that is not there", how: "execFile", program: "missing", args: ["a", "b c"] },
  { name: "execFile: a program that is not there, no arguments", how: "execFile", program: "missing", args: [] },
  { name: "execFile: a working folder that is not there", how: "execFile", program: "plain", args: [], cwd: "nowhere" },
  { name: "execFile: a batch file", how: "execFile", program: "batch", args: ["a"] },
  {
    name: "execFile: shell",
    how: "execFile",
    program: "spaced",
    args: ["x y", '"q"', "a\\b"],
    shell: true,
    config: [["stderr", "in a shell"], ["exit", "2"]],
  },
  { name: "execFile: shell, no arguments", how: "execFile", program: "plain", args: [], shell: true },
];

function errorObject(e: any) {
  if (!e) {
    return null;
  }
  const o: any = { name: e.name, message: e.message };
  for (const k of ["code", "killed", "signal", "cmd", "errno", "syscall", "path", "spawnargs"]) {
    if (k in e) {
      o[k] = e[k];
    }
  }
  return o;
}

/** Output: bytes as hex; a text past 400 units as its length, start and end. */
function data(d: any) {
  if (Buffer.isBuffer(d)) {
    return { hex: d.toString("hex") };
  }
  return typeof d === "string" && d.length > 400 ? { length: d.length, start: d.slice(0, 40), end: d.slice(-40) } : d;
}

async function run(c: Case) {
  const file = programs[c.program];
  if (c.program === "batch") {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, "@echo off\r\n");
  } else if (c.program !== "missing") {
    install(file, c.config ?? []);
  }
  const env = c.env ? (c.name.includes("one more") ? { ...process.env, ...Object.fromEntries(c.env) } : Object.fromEntries(c.env)) : undefined;
  const parent = parentEnv();
  const options: any = {};
  if (env) options.env = env;
  if (c.cwd) options.cwd = path.join(scratch, c.cwd);
  if (c.stdio) options.stdio = c.stdio;
  if (c.detached) options.detached = true;
  if (c.windowsHide) options.windowsHide = true;
  if (c.windowsVerbatimArguments) options.windowsVerbatimArguments = true;
  if (c.shell) options.shell = true;
  if (c.timeout) options.timeout = c.timeout;
  if (c.killSignal) options.killSignal = c.killSignal;
  if (c.maxBuffer) options.maxBuffer = c.maxBuffer;
  if (c.encoding) options.encoding = c.encoding;
  const controller = new AbortController();
  if (c.abort) options.signal = controller.signal;
  const target = c.shell ? `"${file}"` : file;
  let result: any;
  try {
    result = await new Promise((resolve) => {
      if (c.how === "execFile") {
        const child = execFile(target, c.args, options, (err, stdout, stderr) =>
          resolve({
            error: errorObject(err),
            stdout: data(stdout),
            stderr: data(stderr),
            exitCode: child.exitCode,
            signalCode: child.signalCode,
            pid: typeof child.pid === "number",
          }),
        );
        if (c.abort) {
          waitSeen(file).then(() => controller.abort());
        }
        return;
      }
      const child = spawn(target, c.args, options);
      let stdout = "";
      let stderr = "";
      child.stdout?.on("data", (d) => (stdout += d.toString()));
      child.stderr?.on("data", (d) => (stderr += d.toString()));
      child.on("error", (err: any) => resolve({ error: errorObject(err) }));
      if (c.detached) {
        child.unref();
        waitSeen(file).then(() => resolve({ detached: typeof child.pid === "number" }));
        return;
      }
      child.on("close", (code, signal) => resolve({ code, signal, stdout, stderr }));
      if (c.kill) {
        waitSeen(file).then(() => child.kill(c.kill as NodeJS.Signals));
      }
    });
  } catch (err: any) {
    result = { thrown: errorObject(err) };
  }
  if (c.detached) {
    await new Promise((r) => setTimeout(r, 200));
  }
  const seen = c.program === "missing" || c.program === "batch" ? null : takeSeen(file);
  const mask = (v: any): any =>
    typeof v === "string"
      ? maskText(v, masks)
      : Array.isArray(v)
      ? v.map(mask)
      : v && typeof v === "object"
      ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, mask(x)]))
      : v;
  return { ...c, result: mask(result), seen: normalize(seen, parent, masks, !!c.detached || !!c.shell) };
}

// The launcher's spawns run in Electron's main process, not in Node: what Electron adds to its own
// process.env (and so to every child given process.env) is seen by starting Electron itself (no
// window) with a main script that starts the probe with the launcher's environment.
const ELECTRON_MAIN = `
const { app } = require("electron");
const { spawn } = require("child_process");
const fs = require("fs");
const given = JSON.parse(process.env.PPO_ENV_GIVEN);
const added = Object.entries(process.env).filter(([k]) => !given.includes(k));
const child = spawn(process.env.PPO_ELECTRON_PROBE, ["from electron"], { windowsHide: true });
child.on("close", (code) => {
  fs.writeFileSync(process.env.PPO_ELECTRON_OUT, JSON.stringify({ added, code, env: Object.entries(process.env) }));
  app.exit(0);
});
`;

async function inElectron() {
  const electron = path.join(process.cwd(), "node_modules", "electron", "dist", "electron.exe");
  const main = path.join(scratch, "electron-main", "main.js");
  fs.mkdirSync(path.dirname(main), { recursive: true });
  fs.writeFileSync(main, ELECTRON_MAIN);
  const probe = path.join(scratch, "electron-main", "probe.exe");
  install(probe);
  const outFile = path.join(scratch, "electron-main", "out.json");
  const env: Record<string, string> = { ...(process.env as Record<string, string>) };
  delete env.ELECTRON_RUN_AS_NODE;
  env.PPO_ELECTRON_PROBE = probe;
  env.PPO_ELECTRON_OUT = outFile;
  env.PPO_ENV_GIVEN = JSON.stringify([...Object.keys(env), "PPO_ENV_GIVEN"]);
  await new Promise((resolve) => spawn(electron, [main], { env, stdio: "ignore" }).on("close", resolve));
  const got = JSON.parse(fs.readFileSync(outFile, "utf8"));
  return {
    name: "in Electron's main process, the launcher's environment",
    electronAdded: got.added,
    code: got.code,
    seen: normalize(takeSeen(probe), got.env, masks),
  };
}

(async () => {
  const runs = [];
  for (const c of cases) {
    runs.push(await run(c));
  }
  const electron = await inElectron();
  fs.rmSync(scratch, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ runs, electron }, null, 1) + "\n");
})();
