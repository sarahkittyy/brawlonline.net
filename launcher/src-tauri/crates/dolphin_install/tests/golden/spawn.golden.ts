/* eslint-disable */
// How the original's executeCommand (execute_command.ts: spawn(command, args, { env })) starts a program: run
// with the stand-in program (crates/common/node_probe) in Dolphin's place, in a folder with spaces; what the
// program saw (raw command line, environment, working folder, start-up flags, handles, console, job) and what
// executeCommand answered. tests/spawn.rs runs the same calls through the port's `execute_command`. Windows only.
//
//   cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/spawn.golden.ts > src-tauri/crates/dolphin_install/tests/golden/spawn.json
import fs from "fs";
import os from "os";
import path from "path";

import { executeCommand } from "../../../../../src/dolphin/install/execute_command";
import { install, maskText, normalize, parentEnv, takeSeen } from "../../../common/tests/golden/_probe";

// env: null is the launcher's own (process.env); "small" a few names (two differing only in case, no PATH);
// "dolphin" the launcher's own with a name added, as local_installation.ts' dolphinEnv.
const cases: { name: string; args: string[]; env: null | "small" | "dolphin"; config: [string, string][] }[] = [
  { name: "--version, the launcher's environment", args: ["--version"], env: null, config: [["stdout", "Dolphin 5.0-1234\\r\\n"]] },
  { name: "--version, the version on stderr", args: ["--version"], env: "dolphin", config: [["stderr", "  version 1.2.3\\n"]] },
  {
    name: "arguments to quote, a small environment",
    args: ["a b", 'say "hi"', "back\\slash\\", 'tail\\"', "", "ünï côdé"],
    env: "small",
    config: [["stdout", "x"]],
  },
  { name: "a failure, nothing printed", args: ["--version"], env: null, config: [["exit", "3"]] },
  { name: "a failure, stderr", args: ["--version"], env: "dolphin", config: [["stderr", "bad\\n"], ["exit", "4"]] },
];

(async () => {
  const dir = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "dolphin-install-spawn-"));
  const masks: [string, string][] = [
    [dir, "<dir>"],
    [process.cwd(), "<own>"],
  ];
  const exe = path.join(dir, "Dolphin Folder", "Dolphin.exe");
  const runs = [];
  for (const c of cases) {
    install(exe, c.config);
    const parent = parentEnv();
    const env =
      c.env === "small"
        ? { PPO_PROBE_B: "ünï=côdé", ppo_probe_b: "lower", PPO_PROBE_A: "", SystemRoot: process.env.SystemRoot ?? "" }
        : c.env === "dolphin"
          ? { ...process.env, PPO_PROBE_DOLPHIN: "1" }
          : null;
    let result: any;
    try {
      result = { ok: maskText(await executeCommand(exe, c.args, env ? { env } : undefined), masks) };
    } catch (e: any) {
      result = { error: maskText(String(e?.message), masks), code: e?.code ?? null };
    }
    runs.push({ name: c.name, args: c.args, env: c.env, config: c.config, result, seen: normalize(takeSeen(exe), parent, masks) });
  }
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ runs }, null, 1) + "\n");
})();
