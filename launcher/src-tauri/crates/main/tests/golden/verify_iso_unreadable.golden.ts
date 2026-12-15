/**
 * Reference answers of main/verify_iso.ts for an image that cannot be read, for
 * tests/verify_iso.rs: a folder, a missing file and a file another handle holds with no
 * sharing (Windows' "locked": libuv's UV_FS_O_EXLOCK). Each error with Node's fields.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/verify_iso_unreadable.golden.ts > src-tauri/crates/main/tests/golden/verify_iso_unreadable.json
 */
import fs from "fs";
import os from "os";
import path from "path";

import { checkIsoHeader, verifyIsoCached, verifyIsoDetailed } from "../../../../../src/main/verify_iso";

// libuv's flag for a file opened with no sharing (fs.constants lacks it in Electron 34's Node).
const UV_FS_O_EXLOCK = 0x10000000;

async function main() {
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "ppo-iso-unreadable-"));
  const noDir = (text: string) => text.split(dir + path.sep).join("%DIR%");
  const failure = async (call: () => Promise<unknown>) => {
    try {
      return { answer: await call() };
    } catch (err) {
      const e = err as NodeJS.ErrnoException;
      return {
        message: noDir(e.message),
        // (its frames are this machine's paths: the first line only)
        stack: noDir(String(e.stack).split("\n")[0]),
        code: e.code ?? null,
        errno: e.errno ?? null,
        syscall: e.syscall ?? null,
        path: e.path === undefined ? null : noDir(e.path),
        keys: Object.keys(e),
      };
    }
  };
  try {
    const folder = path.join(dir, "folder.iso");
    await fs.promises.mkdir(folder);
    const locked = path.join(dir, "locked.iso");
    await fs.promises.writeFile(locked, Buffer.from("RSBE01\x00\x01", "latin1"));
    const held = process.platform === "win32" ? fs.openSync(locked, fs.constants.O_RDONLY | UV_FS_O_EXLOCK) : null;
    const cases = [];
    for (const name of ["folder.iso", "missing.iso", "locked.iso"]) {
      if (name === "locked.iso" && held === null) {
        continue;
      }
      const p = path.join(dir, name);
      cases.push({
        name,
        checkIsoHeader: await failure(() => checkIsoHeader(p)),
        verifyIsoDetailed: await failure(() => verifyIsoDetailed(p)),
        verifyIsoCached: await failure(() => verifyIsoCached(p, path.join(dir, "cache.json"))),
      });
    }
    if (held !== null) {
      fs.closeSync(held);
    }
    // eslint-disable-next-line no-console
    console.log(JSON.stringify({ cases }, null, 1));
  } finally {
    await fs.promises.rm(dir, { recursive: true, force: true });
  }
}

void main();
