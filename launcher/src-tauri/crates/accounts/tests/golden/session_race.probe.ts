/* eslint-disable */
/**
 * Two saves of sessions.json at once (session_store.ts `_save` from two calls), run many times:
 * which call fails and how, and what the file holds after. Not a golden: it prints a tally
 * (tests/session_race.rs has the outcomes it saw).
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/accounts/tests/golden/session_race.probe.ts [runs] [dir]
 */
import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

const quiet = () => {};
const fakeLog: any = { error: quiet, warn: quiet, info: quiet, verbose: quiet, debug: quiet, silly: quiet };
fakeLog.scope = () => fakeLog;
const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") return { __esModule: true, default: fakeLog };
  return originalLoad.call(this, request, ...rest);
};
const { SessionStore } = require("../../../../../src/accounts/session_store");

async function main() {
  const runs = Number(process.argv[2] ?? 50);
  const root = process.argv[3] ?? fs.mkdtempSync(path.join(os.tmpdir(), "session-race-"));
  const tally: Record<string, number> = {};
  for (let i = 0; i < runs; i++) {
    const dir = path.join(root, String(i));
    fs.mkdirSync(dir, { recursive: true });
    const file = path.join(dir, "sessions.json");
    fs.writeFileSync(file, JSON.stringify({ version: 1, sessions: { old: "plain:o" } }));
    const store = new SessionStore(file, null);
    store.loadSync();
    const outcome = (p: Promise<unknown>) =>
      p.then(
        () => "ok",
        (err: any) => `${err.code}: ${String(err.message).split(dir).join("<dir>")}`,
      );
    const [a, b] = await Promise.all([outcome(store.set("a", "ta")), outcome(store.delete("old"))]);
    const after = JSON.stringify(JSON.parse(fs.readFileSync(file, "utf8")).sessions);
    const left = fs.readdirSync(dir).sort().join(",");
    const key = `set: ${a} | delete: ${b} | file: ${after} | files: ${left}`;
    tally[key] = (tally[key] ?? 0) + 1;
  }
  console.log(JSON.stringify(tally, null, 1));
  fs.rmSync(root, { recursive: true, force: true });
}
main();
