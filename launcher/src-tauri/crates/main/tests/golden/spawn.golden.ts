/* eslint-disable */
// How the original's main module starts programs: driverEventsText (execFile("wevtutil", ..., { timeout,
// windowsHide, maxBuffer })), verifyUpdateSignature's own runner (execFile(..., { shell: true, timeout }): cmd.exe
// starting powershell.exe) and countHops (spawn("tracert", ..., { stdio: ["ignore", "pipe", "ignore"] })), each with
// the stand-in program (crates/common/node_probe) as wevtutil.exe, powershell.exe and tracert.exe in a folder put
// first in PATH. What the program saw (raw command line, environment, working folder, start-up flags, handles,
// console, job) and what each call answered. tests/spawn.rs makes the same calls through the port. Windows only.
//
//   cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/spawn.golden.ts > src-tauri/crates/main/tests/golden/spawn.json
import { spawn } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";

import { v4DefaultGateway } from "network-default-gateway";

import { driverEventsText } from "../../../../../src/main/gpu_driver_events";
import { countHops } from "../../../../../src/main/traceroute";
import { verifyUpdateSignature } from "../../../../../src/main/update_signature";
import { install, maskText, normalize, parentEnv, takeSeen, waitSeen } from "../../../common/tests/golden/_probe";

type Case = { name: string; program: "wevtutil" | "powershell" | "tracert" | "installer" | "gateway"; config: [string, string][] };
const GATEWAY_JSON =
  '[{"ifIndex":5,"NextHop":"192.168.1.1","InterfaceMetric":25,"IPAddress":"192.168.1.20","InterfaceAlias":"Ethernet","AddressFamily":2,"PrefixLength":24,"AddressState":4}]';

const EVENT =
  "<Event><System><Provider Name='Display'/><EventID>4101</EventID><TimeCreated SystemTime='2026-12-01T10:00:00.000Z'/></System>" +
  "<RenderingInfo><Message>Display driver nvlddmkm stopped responding and has successfully recovered.</Message></RenderingInfo></Event>";
const HOPS = "\\r\\nTracing route to 192.0.2.1\\r\\n\\r\\n  1    <1 ms    <1 ms    <1 ms  192.168.1.1\\r\\n  2     *        *        *     Request timed out.\\r\\n  3    12 ms    11 ms    12 ms  192.0.2.1\\r\\n\\r\\nTrace complete.\\r\\n";

export const cases: Case[] = [
  { name: "driverEventsText, an event", program: "wevtutil", config: [["stdout", EVENT]] },
  { name: "driverEventsText, a failure", program: "wevtutil", config: [["stderr", "Failed to read events. Access is denied.\\r\\n"], ["exit", "5"]] },
  {
    name: "verifyUpdateSignature, signed by us",
    program: "powershell",
    config: [["stdout", '{"Status":0,"StatusMessage":"Signature verified.","SignerCertificate":{"Subject":"CN=Test, O=Test"}}']],
  },
  {
    name: "verifyUpdateSignature, not signed",
    program: "powershell",
    config: [["stdout", '{"Status":2,"StatusMessage":"The file is not signed.","SignerCertificate":null}']],
  },
  { name: "countHops, three hops", program: "tracert", config: [["stdout", HOPS]] },
  { name: "countHops, a failure", program: "tracert", config: [["stdout", "Unable to resolve target system name.\\r\\n"], ["exit", "1"]] },
  { name: "countHops, past the time limit", program: "tracert", config: [["stdout", HOPS], ["linger", "20000"]] },
  // electron-updater's BaseUpdater.spawnLog(installer, args): spawn(cmd, args, { stdio: "ignore", env: undefined,
  // detached: true }) and unref(), from Electron's main process (ORIGINAL_XDG_CURRENT_DESKTOP set as Electron sets it).
  { name: "the update's installer, detached", program: "installer", config: [["stdout", "x"]] },
  // network-default-gateway's v4DefaultGateway (network_diagnostics.ts): powershell's Get-NetRoute, then
  // Get-NetIPAddress (what the second saw), spawn with stdio ["pipe", "pipe", "ignore"].
  { name: "v4DefaultGateway", program: "gateway", config: [["stdout", GATEWAY_JSON]] },
  { name: "v4DefaultGateway, powershell fails", program: "gateway", config: [["exit", "1"]] },
];
const INSTALLER_ARGS = ["--updated", "/S", "--force-run", "--package-file=C:\\a b\\p.7z"];

(async () => {
  const dir = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "main-spawn-"));
  const masks: [string, string][] = [
    [dir, "<dir>"],
    [process.cwd(), "<own>"],
  ];
  const bin = path.join(dir, "bin");
  const pathBefore = process.env.PATH;
  // (a short PATH: cmd.exe does not search one past 8191 characters, as cargo test's can be)
  const root = process.env.SystemRoot ?? "C:\\Windows";
  process.env.PATH = `${bin};${root}\\System32;${root}`;
  const installer = path.join(dir, "the update's installer.exe");
  const runs = [];
  for (const c of cases) {
    const exe =
      c.program === "installer"
        ? path.join(dir, "the update", "Brawl Online Setup.exe")
        : path.join(bin, `${c.program === "gateway" ? "powershell" : c.program}.exe`);
    install(exe, c.config);
    const parent = parentEnv();
    const logs: string[] = [];
    let result: any;
    try {
      if (c.program === "wevtutil") {
        result = { ok: await driverEventsText() };
      } else if (c.program === "powershell") {
        const logger = { info: (m: string) => logs.push(`info ${m}`), warn: (m: string) => logs.push(`warn ${m}`) };
        result = { ok: await verifyUpdateSignature(["Test"], installer, logger) };
      } else if (c.program === "gateway") {
        result = { ok: (await v4DefaultGateway()).gateway };
      } else if (c.program === "installer") {
        process.env.ORIGINAL_XDG_CURRENT_DESKTOP = String(process.env.XDG_CURRENT_DESKTOP);
        const p = spawn(exe, INSTALLER_ARGS, { stdio: "ignore", env: undefined, detached: true });
        delete process.env.ORIGINAL_XDG_CURRENT_DESKTOP;
        p.on("error", () => {});
        p.unref();
        result = { ok: p.pid !== undefined };
        await waitSeen(exe);
      } else {
        result = { ok: await countHops("192.0.2.1", { timeoutMs: c.config.some(([k]) => k === "linger") ? 1500 : 9000 }) };
      }
    } catch (e: any) {
      result = { error: maskText(String(e?.message), masks) };
    }
    // (the program ended at the time limit is gone before its folder is emptied)
    await new Promise((r) => setTimeout(r, 300));
    runs.push({
      name: c.name,
      program: c.program,
      config: c.config,
      result: maskValueOf(result, masks),
      logs: logs.map((l) => maskText(l, masks)),
      seen: normalize(takeSeen(exe), parent, masks, c.program === "powershell" || c.program === "installer"),
    });
  }
  process.env.PATH = pathBefore;
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ runs }, null, 1) + "\n");
})();

function maskValueOf(v: any, masks: [string, string][]): any {
  return JSON.parse(maskText(JSON.stringify(v), masks.map(([a, b]) => [JSON.stringify(a).slice(1, -1), b])));
}
