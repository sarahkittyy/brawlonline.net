/* eslint-disable no-console */
/**
 * What the folder services write on the console (not into the log): console.warn of a folder that
 * cannot be read (a missing one, a file, a name with quotes), and generateSubFolderTree's
 * console.log, as Node's console writes them (util.format).
 *
 * The Rust test reads the same folders. The scratch folder is written "<dir>" (its backslashes
 * doubled where util.inspect doubles them: "<dir2>").
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/replays/tests/golden/console.golden.ts > src-tauri/crates/replays/tests/golden/console.json
 */
import { generateSubFolderTree } from "@replays/folder_tree_service";
import { listSubFoldersAsync, streamSlpFiles, streamSubFoldersChunked } from "@replays/streaming_folder_service";
import fs from "fs";
import os from "os";
import path from "path";
import util from "util";

const written: { stream: string; text: string }[] = [];
const consoleLog = console.log;
console.warn = (...args: unknown[]) => written.push({ stream: "stderr", text: `${util.format(...args)}\n` });
console.log = (...args: unknown[]) => written.push({ stream: "stdout", text: `${util.format(...args)}\n` });

const FOLDERS = ["missing", "a file.brep", 'it\'s "quoted"', "ok"];

async function main() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "replays-console-"));
  const cases: unknown[] = [];
  try {
    fs.writeFileSync(path.join(dir, "a file.brep"), "x");
    fs.mkdirSync(path.join(dir, "ok"));
    for (const name of FOLDERS) {
      const folder = path.join(dir, name);
      for (const op of ["list", "folders", "files", "tree"]) {
        written.splice(0, written.length);
        if (op === "list") {
          await listSubFoldersAsync(folder);
        } else if (op === "tree") {
          await generateSubFolderTree(folder);
        } else {
          const stream = op === "folders" ? streamSubFoldersChunked(folder, 5) : streamSlpFiles(folder, 5);
          // eslint-disable-next-line no-restricted-syntax, @typescript-eslint/no-unused-vars
          for await (const _ of stream) {
            // (Every progress.)
          }
        }
        const mask = (text: string) => text.split(dir.replace(/\\/g, "\\\\")).join("<dir2>").split(dir).join("<dir>");
        cases.push({ folder: name, op, written: written.map((w) => ({ ...w, text: mask(w.text) })) });
      }
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
  console.log = consoleLog;
  console.log(JSON.stringify({ cases }, null, 1));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
