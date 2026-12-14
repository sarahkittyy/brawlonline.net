/* eslint-disable */
// How the original starts the programs of EmissaryRecomp's install and launch, with the stand-in program
// (crates/common/node_probe) in each one's place: the system's tar (unpackArchive, with SystemRoot pointing at a
// scratch folder whose System32\tar.exe is the stand-in), the game's engine question (askEngine), its disc probe
// (runProbe), DolphinTool's extract (runExtract) and taskkill (closeEmissary on Windows; found through PATH, a
// scratch folder put first). What each program saw (raw command line, environment, working folder, start-up flags,
// handles, console, job) and what each call gave. tests/spawn.rs runs the port's. Windows only.
//
//   cd launcher/src-tauri && cargo build -p ppo-common --bin ppo-node-probe
//   cd .. && node src-tauri/tools/golden/run.js src-tauri/crates/emissary/tests/golden/spawn.golden.ts > src-tauri/crates/emissary/tests/golden/spawn.json
import fs from "fs";
import os from "os";
import path from "path";

import { closeEmissary } from "../../../../../src/dolphin/emissary/close";
import { askEngine, runExtract, runProbe, unpackArchive } from "../../../../../src/dolphin/emissary/emissary";
import { install, maskText, normalize, parentEnv, takeSeen } from "../../../common/tests/golden/_probe";

(async () => {
  const dir = fs.mkdtempSync(path.join(process.env.PPO_SPAWN_SCRATCH ?? os.tmpdir(), "emissary-spawn-"));
  const masks: [string, string][] = [
    [dir, "<dir>"],
    [process.cwd(), "<own>"],
  ];
  const mask = (v: any): any => (typeof v === "string" ? maskText(v, masks) : v);
  const game = path.join(dir, "Emissary Recomp", "WiiCompiled.exe");
  const tool = path.join(dir, "tool", "DolphinTool.exe");
  const tar = path.join(dir, "sysroot", "System32", "tar.exe");
  const taskkill = path.join(dir, "bin", "taskkill.exe");
  const runs = [];
  const run = async (name: string, exe: string, config: [string, string][], call: () => Promise<any>) => {
    install(exe, config);
    const parent = parentEnv();
    let result: any;
    try {
      result = { ok: mask(await call()) };
    } catch (e: any) {
      result = { error: mask(String(e?.message)) };
    }
    runs.push({ name, config, result, seen: normalize(takeSeen(exe), parent, masks) });
  };

  const systemRoot = process.env.SystemRoot;
  process.env.SystemRoot = path.join(dir, "sysroot");
  await run("unpackArchive, a .tar.gz", tar, [["stderr", "tar: oops"], ["exit", "1"]], () =>
    unpackArchive(path.join(dir, "the release.tar.gz"), path.join(dir, "out dir"), new AbortController().signal),
  );
  process.env.SystemRoot = systemRoot;

  await run("askEngine", game, [["stdout", "engine_usa.dll\\r\\n"]], () => askEngine(game));
  await run("runProbe", game, [["stdout", "hello\\ndisc-probe: ok rvz\\r\\n"], ["exit", "0"]], () =>
    runProbe(game, path.join(dir, "the disc.rvz"), new AbortController().signal),
  );
  const percents: number[] = [];
  await run("runExtract", tool, [["stderr", "Extracting: x | 50%\\r\\nExtracting: y | 100%\\r\\n"], ["stdout", "some output"]], () =>
    runExtract(tool, path.join(dir, "the disc.iso"), path.join(dir, "out dir"), (p) => percents.push(p), new AbortController().signal).then(
      () => percents,
    ),
  );

  const PATH = process.env.PATH;
  process.env.PATH = `${path.dirname(taskkill)};${PATH}`;
  await run("closeEmissary, taskkill", taskkill, [], () =>
    closeEmissary(4242, () => !fs.existsSync(`${taskkill}.seen.json`), () => undefined, {
      platform: "win32",
      sleep: (ms) => new Promise((r) => setTimeout(r, 20)),
    }),
  );
  process.env.PATH = PATH;

  fs.rmSync(dir, { recursive: true, force: true });
  process.stdout.write(JSON.stringify({ runs }, null, 1) + "\n");
})();
