/**
 * The launcher's look extracted by the original from the real game files of this machine, for
 * tests/goldens/real_data.rs to compare the port's with, file by file. Nothing of it is committed: the folder it
 * writes is given on the command line and holds art of the game.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/real_data.ts <folder>
 *   BRAWL_ASSETS_REFERENCE=<folder> cargo test -p ppo-brawl-assets --test goldens real_data
 *
 * The files are those of integration.test.ts (BRAWL_DISC_FOLDER and PPLUS_SD_RAW override them).
 */
import path from "path";

import { extractBrawlAssets, keepSdFiles } from "../../../../../src/brawl_assets/extract";

const DISC = process.env.BRAWL_DISC_FOLDER ?? "D:/code/pm_rollback/game/rev1-extract/DATA/files";
const SD = process.env.PPLUS_SD_RAW ?? "D:/code/pm_rollback/run/template-user/Wii/sd.raw";

async function main() {
  const out = process.argv[2];
  if (!out) {
    throw new Error("the folder to write is not given");
  }
  const disc = { kind: "folder" as const, path: DISC };
  await extractBrawlAssets({ disc, sdRawPath: SD, cacheDir: path.join(out, "with-sd"), allCostumes: true });
  await extractBrawlAssets({ disc, cacheDir: path.join(out, "disc-only") });
  await keepSdFiles({ disc, sdRawPath: SD, destDir: path.join(out, "kept") });
  await keepSdFiles({ sdRawPath: SD, destDir: path.join(out, "kept-no-disc") });
}

main().catch((e) => {
  // eslint-disable-next-line no-console
  console.error(e);
  process.exit(1);
});
