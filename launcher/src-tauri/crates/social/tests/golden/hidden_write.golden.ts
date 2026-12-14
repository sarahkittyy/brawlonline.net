/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, global-require, @typescript-eslint/no-var-requires */
/**
 * The ignore list's write when it fails (shared_files.ts `writeHidden`), for crates/social (tests/hidden_write.rs):
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/hidden_write.golden.ts > src-tauri/crates/social/tests/golden/hidden_write.json
 *
 * - `writes`: each case's folders and files made first, then `writeHidden(onlineDir, [uid])`: its error's `code` and
 *   `message` (or none), and the files after.
 * - `endpoint`: `social_setIgnored` (setup.ts) without a connection when the list cannot be written: the rejection as
 *   the page reads it, and the first line of what the client logged.
 *
 * In the texts the case's folder is `<dir>` and the process id `<pid>`.
 */
import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

Object.defineProperty(process, "type", { value: "browser" });

const logged: string[] = [];
const fakeLog: any = {};
for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
  // electron-log writes an Error as its stack: the first line is `${err}`.
  fakeLog[level] = (...args: unknown[]) =>
    logged.push(
      `${level}: ${args.map((a) => (a instanceof Error ? String(a.stack).split("\n")[0] : String(a))).join(" ")}`,
    );
}
fakeLog.scope = () => fakeLog;
type Handler = (event: unknown, payload: unknown) => Promise<{ result: unknown }>;
const handlers = new Map<string, Handler>();
let userData = "";

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "electron") {
    return {
      app: { getPath: () => userData },
      ipcMain: {
        handle: (name: string, handler: Handler) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      BrowserWindow: { getAllWindows: () => [] },
      ipcRenderer: {},
    };
  }
  return originalLoad.call(this, request, ...rest);
};

const { writeHidden } = require("../../../../../src/social/shared_files");
const setupSocialIpc = require("../../../../../src/social/setup").default;

const CAROL = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

/** Paths under the case's folder; a name ending in "/" is a folder, else a file with that text. */
type Case = { name: string; make: string[]; online: string };
const cases: Case[] = [
  { name: "the folder is there", make: ["Online/"], online: "Online" },
  { name: "no folder", make: [], online: "User/Online" },
  { name: "the online folder is a file", make: ["Online"], online: "Online" },
  { name: "a folder above is a file", make: ["User"], online: "User/Online" },
  { name: "two folders above are files", make: ["User"], online: "User/Deeper/Online" },
  { name: "the list is an empty folder", make: ["Online/chat-hidden.json/"], online: "Online" },
  {
    name: "the list is a folder with a file",
    make: ["Online/chat-hidden.json/", "Online/chat-hidden.json/x"],
    online: "Online",
  },
  {
    name: "the temporary file is a folder",
    make: [`Online/chat-hidden.json.launcher.${process.pid}.tmp/`],
    online: "Online",
  },
];

const masked = (text: string, dir: string) => text.split(dir).join("<dir>").split(String(process.pid)).join("<pid>");

function listFiles(dir: string, base = dir): string[] {
  return fs
    .readdirSync(dir, { withFileTypes: true })
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
    .flatMap((entry) => {
      const full = path.join(dir, entry.name);
      const rel = path.relative(base, full).split(path.sep).join("/");
      return entry.isDirectory()
        ? [`${rel}/`, ...listFiles(full, base)]
        : [`${rel} ${fs.readFileSync(full, "utf8").length}`];
    })
    .map((name) => masked(name, base));
}

function make(dir: string, entries: string[]) {
  for (const entry of entries) {
    const full = path.join(dir, entry);
    if (entry.endsWith("/")) {
      fs.mkdirSync(full, { recursive: true });
    } else {
      fs.mkdirSync(path.dirname(full), { recursive: true });
      fs.writeFileSync(full, "x");
    }
  }
}

async function main() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "social-hidden-write-"));
  const writes = [];
  for (const [i, c] of cases.entries()) {
    const dir = path.join(root, String(i));
    fs.mkdirSync(dir);
    make(dir, c.make);
    let error: unknown = null;
    try {
      await writeHidden(path.join(dir, ...c.online.split("/")), [CAROL]);
    } catch (err: any) {
      error = { code: err.code ?? null, message: masked(err.message, dir) };
    }
    writes.push({
      ...c,
      make: c.make.map((entry) => entry.split(String(process.pid)).join("<pid>")),
      error,
      after: listFiles(dir),
    });
  }

  // The endpoint.
  const dir = path.join(root, "endpoint");
  userData = dir;
  make(dir, ["Online/chat-hidden.json/"]);
  setupSocialIpc({
    accountsManager: { sessionToken: async () => undefined },
    accountsApi: "http://127.0.0.1:9",
    dolphinManager: { netplayOnlineDir: () => path.join(dir, "Online") },
  });
  logged.length = 0;
  let rejected: string | null = null;
  try {
    await handlers.get("social_setIgnored")!({}, { uid: CAROL, ignored: true });
  } catch (err) {
    rejected = masked(`Error invoking remote method 'social_setIgnored': ${err}`, dir);
  }
  await new Promise((resolve) => setTimeout(resolve, 100));
  const endpoint = { rejected, logged: logged.map((line) => masked(line, dir)) };

  console.log(JSON.stringify({ writes, endpoint }, null, 1));
  fs.rmSync(root, { recursive: true, force: true });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
