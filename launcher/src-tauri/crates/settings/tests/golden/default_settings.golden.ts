/* eslint-disable */
/**
 * `defaultAppSettings` (src/settings/default_settings.ts) as the TypeScript makes it, for the Rust
 * port's test `default_settings_golden`: with the product's replay folder there, an earlier
 * name's, both, neither, and where Electron cannot name the Documents folder.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/settings/tests/golden/default_settings.golden.ts > src-tauri/crates/settings/tests/golden/default_settings.json
 *
 * The scratch folder is written as `<root>` in the file.
 */
import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-settings-golden-"));

let root = "";
let documents = true;
const errors: string[] = [];

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: {
        isPackaged: false,
        getPath: (name: string) => {
          if (name === "home") {
            return path.join(root, "home");
          }
          if (name === "documents") {
            if (!documents) {
              throw new Error("Failed to get 'documents' path");
            }
            return path.join(root, "home", "Documents");
          }
          throw new Error(`getPath(${name})`);
        },
      },
    };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: { error: (...args: unknown[]) => errors.push(args.join(" ")) } };
  }
  return originalLoad.call(this, request, ...rest);
};

const req = Module.createRequire(path.join(process.cwd(), "src", "settings", "index.js"));

const cases: { name: string; folders: string[]; documents: boolean }[] = [
  { name: "a new PC: nothing there", folders: [], documents: true },
  { name: "the product's folder is there", folders: ["home/Documents/Brawl Online"], documents: true },
  { name: "only an earlier name's folder is there", folders: ["home/Documents/PlusOnline"], documents: true },
  {
    name: "both are there",
    folders: ["home/Documents/Brawl Online", "home/Documents/PlusOnline"],
    documents: true,
  },
  { name: "folders in home do not count on Windows", folders: ["home/Brawl Online", "home/PlusOnline"], documents: true },
  { name: "no Documents folder: home", folders: [], documents: false },
  { name: "no Documents folder: an earlier name's in home", folders: ["home/PlusOnline"], documents: false },
];

const out = cases.map((c, i) => {
  root = path.join(scratch, `case-${i}`);
  documents = c.documents;
  errors.length = 0;
  fs.mkdirSync(path.join(root, "home", "Documents"), { recursive: true });
  for (const folder of c.folders) {
    fs.mkdirSync(path.join(root, folder), { recursive: true });
  }
  const file = req.resolve("./default_settings");
  delete req.cache[file];
  const { defaultAppSettings } = req("./default_settings");
  const json = JSON.stringify(defaultAppSettings).split(JSON.stringify(root).slice(1, -1)).join("<root>");
  return { ...c, json, errors: [...errors] };
});

fs.rmSync(scratch, { recursive: true, force: true });
console.log(JSON.stringify({ platform: process.platform, cases: out }, null, 1));
