/* eslint-disable */
// How the original's DiscIsoSource (sources.ts) starts DolphinTool: its own `defaultExec` (execFile with
// windowsHide and a 16 MiB maxBuffer) run with the stand-in program (crates/common/node_probe) in
// DolphinTool's place, the disc in a folder with spaces; what the program saw (raw command line, environment,
// working folder, start-up flags, handles, console, job) and what `read` answered. tests/spawn.rs runs the
// same reads through the port's `default_exec`. Windows only.
//
//   cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/spawn.golden.ts > src-tauri/crates/brawl_assets/tests/golden/spawn.json
import fs from "fs";
import os from "os";
import path from "path";

import { DiscIsoSource } from "../../../../../src/brawl_assets/sources";
import { install, maskText, normalize, parentEnv, takeSeen } from "../../../common/tests/golden/_probe";

const cases: { name: string; rel: string; config: [string, string][] }[] = [
  { name: "a path that is not on the disc", rel: "a.pac", config: [["stderr", "No file/folder was extracted.\\r\\n"], ["exit", "1"]] },
  { name: "a failure", rel: "dir/b c.pac", config: [["stdout", "out é"], ["stderr", "something broke"], ["exit", "2"]] },
  { name: "it ran, nothing written", rel: "x.brres", config: [] },
];

(async () => {
  const dir = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "brawl-assets-spawn-"));
  const masks: [string, string][] = [
    [dir, "<dir>"],
    [process.cwd(), "<own>"],
  ];
  // (a folder without spaces: libuv then writes the program unquoted)
  const tool = path.join(dir, "tool", "DolphinTool.exe");
  const iso = path.join(dir, "the disc.iso");
  fs.writeFileSync(iso, "a disc");
  const runs = [];
  for (const c of cases) {
    install(tool, c.config);
    const parent = parentEnv();
    let result: any;
    try {
      const src = await DiscIsoSource.open({ isoPath: iso, dolphinToolPath: tool, tmpDir: path.join(dir, "tmp") });
      try {
        const data = await src.read(c.rel);
        result = { ok: data ? data.length : null };
      } catch (e: any) {
        result = { error: maskText(String(e?.message), masks) };
      }
      await src.close();
    } catch (e: any) {
      result = { openError: maskText(String(e?.message), masks) };
    }
    runs.push({ name: c.name, rel: c.rel, config: c.config, result, seen: normalize(takeSeen(tool), parent, masks) });
  }
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ runs }, null, 1) + "\n");
})();
