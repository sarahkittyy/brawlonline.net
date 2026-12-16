// Stages our game plugin for packaging: copies it into release/plugins/ and writes a manifest
// ({file, size, sha256}) next to it. One plugin for every build of the game (game-code/build.sh,
// PPOnline/include/variant.h). The packages ship that folder as
// <resources>/plugins (electron-builder.json extraResources), and the packaged launcher checks a binary against its
// manifest before installing it on the SD card. See PPLUS_PORTING.md, "Shipping the plugin".
//
//   npm run stage:plugin                       # from ../game-code/PPOnline/PPOnline*.rel
//   PPO_PLUGIN_PATH=path/to/PPOnline.rel npm run stage:plugin
const crypto = require("crypto");
const fs = require("fs");
const path = require("path");

const root = path.join(__dirname, "../..");
const own = process.env.PPO_PLUGIN_PATH || path.resolve(root, "..", "game-code", "PPOnline", "PPOnline.rel");
const outDir = path.join(root, "release", "plugins");
const FILES = ["PPOnline.rel"];
// The per-build files of launchers before 2026-12-06, in case a release folder still has them.
for (const old of ["PPOnline-pex.rel", "PPOnline-pex.json", "PPOnline-rex.rel", "PPOnline-rex.json"]) {
  fs.rmSync(path.join(outDir, old), { force: true });
}

fs.mkdirSync(outDir, { recursive: true });
for (const file of FILES) {
  const src = own;
  if (!fs.existsSync(src)) {
    console.error(`stage-plugin: ${src} not found. Build game-code (build.sh) first or set PPO_PLUGIN_PATH.`);
    process.exit(1);
  }
  const data = fs.readFileSync(src);
  const manifest = {
    file,
    size: data.length,
    sha256: crypto.createHash("sha256").update(data).digest("hex"),
  };
  fs.writeFileSync(path.join(outDir, file), data);
  fs.writeFileSync(path.join(outDir, file.replace(/\.rel$/, ".json")), JSON.stringify(manifest, null, 2) + "\n");
  console.log(`stage-plugin: ${src} -> ${outDir} (${manifest.size} bytes, sha256 ${manifest.sha256})`);
}
