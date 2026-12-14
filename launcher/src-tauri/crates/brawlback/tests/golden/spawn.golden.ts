/* eslint-disable */
// How the original's Brawlback module starts its Dolphin: install.ts' validateTicket and discMd5 (its runDolphin)
// with their own execFile (windowsHide, { ...process.env }, a 60 s timeout or the signal), and match.ts' spawn
// (files.dolphin, args, { env: { ...process.env }, stdio: "ignore", windowsHide: false }) made with the same
// options here (startMatch needs a whole match), each with the stand-in program (crates/common/node_probe) as
// the Dolphin. What the program saw (raw command line, environment, working folder, start-up flags, handles,
// console, job) and what each call answered. tests/spawn.rs makes the same calls through the port. Windows only.
//
//   cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/spawn.golden.ts > src-tauri/crates/brawlback/tests/golden/spawn.json
import { spawn } from "child_process";
import fs from "fs";
import os from "os";
import path from "path";

import { BrawlbackFiles, discMd5, validateTicket } from "../../../../../src/dolphin/brawlback/install";
import { install, maskText, normalize, parentEnv, takeSeen, waitSeen } from "../../../common/tests/golden/_probe";

type Call = "validateTicket" | "discMd5" | "spawn" | "spawn, killed";
const cases: { name: string; call: Call; config: [string, string][] }[] = [
  { name: "validateTicket, taken", call: "validateTicket", config: [] },
  { name: "validateTicket, refused", call: "validateTicket", config: [["stdout", "checking\\n"], ["stderr", "The ticket has expired.\\r\\nmore\\r\\n"], ["exit", "2"]] },
  { name: "discMd5, no answer written", call: "discMd5", config: [] },
  { name: "discMd5, a failure", call: "discMd5", config: [["exit", "3"]] },
  { name: "a match's Dolphin", call: "spawn", config: [["exit", "7"]] },
  { name: "a match's Dolphin, stopped", call: "spawn, killed", config: [["linger", "20000"]] },
];

function masked(s: string, masks: [string, string][]): string {
  return maskText(s, masks).replace(/(brawlback-[a-z-]+)-\d+-\d+\.json/g, "$1-<n>.json");
}

(async () => {
  const dir = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "brawlback-spawn-"));
  const masks: [string, string][] = [
    [dir, "<dir>"],
    [os.tmpdir(), "<tmp>"],
    [process.cwd(), "<own>"],
  ];
  const files = new BrawlbackFiles(path.join(dir, "Brawlback Root"), "Dolphin.exe");
  const disc = path.join(dir, "the disc.iso");
  fs.writeFileSync(disc, "a disc");
  const runs = [];
  for (const c of cases) {
    const exe = files.dolphin;
    install(exe, c.config);
    const parent = parentEnv();
    let result: any;
    try {
      if (c.call === "validateTicket") {
        result = { ok: await validateTicket(files, { a: 1 }) };
      } else if (c.call === "discMd5") {
        result = { ok: await discMd5(files, disc) };
      } else {
        const child = spawn(exe, ["--user", files.user, "--batch", "--brawlback-ticket", path.join(dir, "ticket.json")], {
          env: { ...process.env },
          stdio: "ignore",
          windowsHide: false,
        });
        const exited = new Promise<any>((resolve) => {
          child.on("error", (e) => resolve({ error: e.message }));
          child.on("exit", (code, signal) => resolve({ code, signal }));
        });
        if (c.call === "spawn, killed") {
          await waitSeen(exe);
          child.kill();
        }
        result = { ok: await exited };
      }
    } catch (e: any) {
      result = { error: masked(String(e?.message), masks) };
    }
    await new Promise((r) => setTimeout(r, 200));
    const seen = normalize(takeSeen(exe), parent, masks);
    if (seen && typeof seen.cmdline === "string") {
      seen.cmdline = masked(seen.cmdline, masks);
    }
    runs.push({ name: c.name, call: c.call, config: c.config, result, seen });
  }
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ runs }, null, 1) + "\n");
})();
