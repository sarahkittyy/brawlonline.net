/* eslint-disable */
// How the original starts DolphinTool for an SD card (sd_hash.ts `sdCardRoot`, sd_listing.ts `readSdListing` and
// `compareSdListing`: spawn with windowsHide), with the stand-in program (crates/common/node_probe) in
// DolphinTool's place: what it saw (raw command line, environment, working folder, start-up flags, handles,
// console, job) and what each call answered. tests/spawn.rs runs the port's. Windows only. A temporary file's
// name is `<tmp>\brawl-online-<what>-<uuid>.bin`.
//
//   cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_mods/tests/golden/spawn.golden.ts > src-tauri/crates/dolphin_mods/tests/golden/spawn.json
import fs from "fs";
import os from "os";
import path from "path";

import { sdCardRoot } from "../../../../../src/dolphin/mods/sd_hash";
import { compareSdListing, readSdListing } from "../../../../../src/dolphin/mods/sd_listing";
import { install, maskText, normalize, parentEnv, takeSeen } from "../../../common/tests/golden/_probe";

const ROOT = "ab".repeat(32);

(async () => {
  const dir = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "mods-spawn-"));
  const masks: [string, string][] = [
    [dir, "<dir>"],
    [process.cwd(), "<own>"],
    [os.tmpdir(), "<tmp>"],
  ];
  const mask = (s: string) => maskText(s, masks).replace(/brawl-online-([a-z-]+)-[0-9a-f-]{36}\.bin/g, "brawl-online-$1-<uuid>.bin");
  const tool = path.join(dir, "Dolphin Tool", "DolphinTool.exe");
  const sd = path.join(dir, "the card.raw");
  const user = path.join(dir, "User");
  const cases: { name: string; config: [string, string][]; run: () => Promise<unknown> }[] = [
    {
      name: "sdCardRoot",
      config: [["stdout", `${ROOT}\\r\\n`], ["stderr", "progress 1 2\\nprogress 2 2\\n"]],
      run: async () => {
        const progress: number[][] = [];
        const root = await sdCardRoot(tool, sd, user, (done, total) => progress.push([done, total]));
        return { root, progress };
      },
    },
    { name: "sdCardRoot, a failure", config: [["stderr", "no card here\\n"], ["exit", "3"]], run: () => sdCardRoot(tool, sd, user) },
    { name: "readSdListing", config: [["stdout", ROOT]], run: () => readSdListing(tool, sd, user) },
    {
      name: "compareSdListing",
      config: [["stdout", ""]],
      run: () => compareSdListing(tool, sd, user, Buffer.from("a listing"), ROOT),
    },
  ];
  const runs = [];
  for (const c of cases) {
    install(tool, c.config);
    const parent = parentEnv();
    let result: any;
    try {
      result = { ok: await c.run() };
    } catch (e: any) {
      result = { error: mask(String(e?.message)) };
    }
    const seen = normalize(takeSeen(tool), parent, masks);
    if (seen) {
      seen.cmdline = mask(seen.cmdline);
    }
    runs.push({ name: c.name, config: c.config, result, seen });
  }
  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ root: ROOT, runs }, null, 1) + "\n");
})();
