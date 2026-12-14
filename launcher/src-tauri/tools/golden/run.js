/* eslint-disable */
// Runs a TypeScript file of the launcher's with its path aliases (@common/..., utils/...), under the
// launcher's own Electron as Node (so native modules such as better-sqlite3 load):
//   node src-tauri/tools/golden/run.js <script.ts> [args...]
const { spawnSync } = require("child_process");
const path = require("path");

const launcher = path.resolve(__dirname, "..", "..", "..");
const electron = path.join(
  launcher,
  "node_modules",
  "electron",
  "dist",
  process.platform === "win32"
    ? "electron.exe"
    : process.platform === "darwin"
    ? "Electron.app/Contents/MacOS/Electron"
    : "electron",
);
const [script, ...args] = process.argv.slice(2);
if (!script) {
  console.error("node run.js <script.ts> [args...]");
  process.exit(2);
}
const result = spawnSync(
  electron,
  ["-r", "ts-node/register", "-r", "tsconfig-paths/register", path.resolve(script), ...args],
  {
    cwd: launcher,
    stdio: "inherit",
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "1", TS_NODE_TRANSPILE_ONLY: "true", TS_NODE_PROJECT: path.join(launcher, "tsconfig.json") },
  },
);
process.exit(result.status ?? 1);
