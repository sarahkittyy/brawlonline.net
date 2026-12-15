/* eslint-disable */
// The stand-in program for the golden scripts of how programs are started (node_probe/main.rs),
// and what it saw made comparable as src/node_probe.rs makes it on the Rust side: see that file.
// Build it first: cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
import fs from "fs";
import path from "path";

export const PROBE =
  process.env.PPO_NODE_PROBE ?? "E:\\brawl-online-testing\\tauri-launcher\\target\\debug\\ppo-node-probe.exe";

export const REQUIRED = [
  "HOMEDRIVE",
  "HOMEPATH",
  "LOGONSERVER",
  "PATH",
  "SYSTEMDRIVE",
  "SYSTEMROOT",
  "TEMP",
  "USERDOMAIN",
  "USERNAME",
  "USERPROFILE",
  "WINDIR",
];

/** The probe copied to `dest`, with its `<exe>.cfg` from `config`. */
export function install(dest: string, config: [string, string][] = []) {
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.copyFileSync(PROBE, dest);
  fs.writeFileSync(`${dest}.cfg`, config.map(([k, v]) => `${k}=${v}\n`).join(""));
  fs.rmSync(`${dest}.seen.json`, { force: true });
}

/** What the probe at `exe` wrote, taken away (null when nothing). */
export function takeSeen(exe: string): any {
  const file = `${exe}.seen.json`;
  if (!fs.existsSync(file)) {
    return null;
  }
  const value = JSON.parse(fs.readFileSync(file, "utf8"));
  fs.rmSync(file, { force: true });
  return value;
}

/** Waits (at most a minute) for the probe at `exe` to have written what it saw. */
export async function waitSeen(exe: string) {
  for (let i = 0; i < 2400; i++) {
    if (fs.existsSync(`${exe}.seen.json`)) {
      await new Promise((r) => setTimeout(r, 50));
      return;
    }
    await new Promise((r) => setTimeout(r, 25));
  }
}

// cmd.exe gives its children PROMPT=$P$G when its own environment has none; a child started through a
// shell then has a name its parent lacks. Have it in every script that records children, so that a
// golden file is the same from any shell (the Rust tests with shell cases do the same).
if (process.platform === "win32" && process.env.PROMPT === undefined) {
  process.env.PROMPT = "$P$G";
}

/** process.env as [name, value] pairs. */
export function parentEnv(): [string, string][] {
  return Object.entries(process.env).map(([k, v]) => [k, String(v)]);
}

export function maskText(s: string, masks: [string, string][]): string {
  for (const [from, to] of masks) {
    if (from) {
      s = s.split(from).join(to);
    }
  }
  return s.replace(/\\uv\\[0-9A-F]{16}-\d+/g, "\\uv\\<id>");
}

function maskValue(v: any, masks: [string, string][]): any {
  return typeof v === "string"
    ? maskText(v, masks)
    : Array.isArray(v)
    ? v.map((x) => maskValue(x, masks))
    : v && typeof v === "object"
    ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, maskValue(x, masks)]))
    : v;
}

export function normalize(seen: any, parent: [string, string][], masks: [string, string][], outerJob = false): any {
  if (seen === null) {
    return null;
  }
  const out: any = {};
  for (const [key, value] of Object.entries(seen)) {
    if (key !== "env") {
      out[key] = maskValue(value, masks);
      continue;
    }
    const kept: any[] = [];
    let hidden = 0;
    const names = new Set<string>();
    for (const [name, val] of value as [string, string][]) {
      if (name.startsWith("=")) {
        hidden++;
        continue;
      }
      const up = name.toUpperCase();
      names.add(up);
      const theirs = parent.find(([k]) => k.toUpperCase() === up)?.[1];
      if (up.startsWith("PPO_PROBE") || theirs !== val) {
        kept.push([name, maskText(val, masks)]);
      } else if (REQUIRED.includes(up)) {
        kept.push([up]);
      }
    }
    out.env = kept;
    out.parentAll = parent.every(([k]) => names.has(k.toUpperCase()));
    out.hidden = hidden;
  }
  // (a detached child is in its parent's job; a program a shell starts leaves libuv's silently)
  if (outerJob && "job" in out) {
    out.job = "parent's";
  }
  return out;
}
