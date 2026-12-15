/* eslint-disable */
/**
 * What utils/ipc.ts writes to main.log when an endpoint's handler rejects (`log.error(err)` on the
 * scope "ipc", electron-log 5.4.3), for rejections of many kinds, under the launcher's own Electron
 * (its main process): the real makeEndpoint registers each handler with ipcMain, and the handler
 * ipcMain holds is called as an invoke from the page would call it.
 *
 *   cd launcher
 *   node_modules/electron/dist/electron.exe src-tauri/crates/platform/tests/golden/ipc_rejection.golden.js <an empty scratch folder>
 *   copy <scratch>/ipc_rejection.json src-tauri/crates/platform/tests/golden/ipc_rejection.json
 *
 * Nothing is written outside the scratch folder: userData is moved there first.
 */
const { app, ipcMain } = require("electron");
const fs = require("fs");
const path = require("path");

const scratch = path.resolve(process.argv[2] || "");
if (!process.argv[2] || !fs.existsSync(scratch)) {
  console.error("electron ipc_rejection.golden.js <an empty scratch folder>");
  app.exit(2);
}
app.setPath("userData", path.join(scratch, "userData"));
app.setPath("sessionData", path.join(scratch, "userData"));
app.setAppLogsPath(path.join(scratch, "logs"));

const launcher = path.resolve(__dirname, "../../../../..");
require(path.join(launcher, "node_modules/ts-node")).register({ transpileOnly: true, project: path.join(launcher, "tsconfig.json") });
// The electron-log utils/ipc.ts imports (the same module instance).
const log = require(require.resolve("electron-log", { paths: [path.join(launcher, "src/utils")] }));
const { makeEndpoint } = require(path.join(launcher, "src/utils/ipc.ts"));

const logFile = path.join(scratch, "logs", "main.log");
log.transports.file.resolvePathFn = () => logFile;
log.transports.file.level = "silly";
log.transports.console.level = false;
log.transports.ipc.level = false;
const FIXED = new Date(2026, 11, 15, 10, 4, 5, 78);
log.hooks.push((message) => ({ ...message, date: FIXED }));

function readLog() {
  return fs.existsSync(logFile) ? fs.readFileSync(logFile, "utf8") : "";
}

const withFields = Object.assign(new Error("with fields"), { code: "E_FIELDS", errno: -4058, path: "C:\\x" });
const typeError = new TypeError("e.map is not a function");
const long = { code: "SQLITE_MISMATCH", message: "a message long enough to break the line", extra: [1, 2, 3] };
const deep = { a: { b: { c: { d: { e: 1 } } } } };

// [name, reason, what the port is given: the thrown value as JSON, or an Error's name and message]
const reasons = [
  ["plain object (the database worker's)", { code: "SQLITE_MISMATCH" }],
  ["nested object", { outer: { inner: [1, "two", null], flag: true }, n: -0.5 }],
  ["deep object", deep],
  ["long object", long],
  ["empty object", {}],
  ["array", [1, "two", { three: 3 }]],
  ["empty array", []],
  ["string", "a string"],
  ["string with a quote", "it's \"quoted\""],
  ["number", 42],
  ["fraction", 1.5],
  ["true", true],
  ["null", null],
  ["undefined", undefined],
  ["Error", new Error("boom")],
  ["Error with extra fields", withFields],
  ["TypeError", typeError],
  ["object with a message", { message: "looks like an error" }],
  ["object with a message and a code", { message: "looks like an error", code: "E_LOOK" }],
  ["object with a string that has a quote", { text: "it's" }],
];

app.whenReady().then(async () => {
  const cases = [];
  let i = 0;
  for (const [name, reason] of reasons) {
    const channel = `ipcRejection${i++}`;
    makeEndpoint.main(channel, {}, {}).main.handle(async () => {
      throw reason;
    });
    const handler = ipcMain._invokeHandlers.get(channel);
    if (typeof handler !== "function") {
      throw new Error(`no handler for ${channel}`);
    }
    const before = readLog();
    let rejected = false;
    await handler({}, {}).catch(() => {
      rejected = true;
    });
    const after = readLog();
    const isError = reason instanceof Error;
    cases.push({
      name,
      rejected,
      given: isError
        ? { error: { name: reason.name, message: reason.message } }
        : reason === undefined
          ? { undefined: true }
          : { thrown: reason },
      // (an Error's stack frames name this machine's paths: they are counted, not kept)
      file: (after.startsWith(before) ? after.slice(before.length) : `MISMATCH ${after}`)
        .split("\n")
        .filter((line) => !line.startsWith("    at "))
        .join("\n"),
      frames: (after.slice(before.length).match(/\n {4}at /g) || []).length,
    });
  }
  fs.writeFileSync(path.join(scratch, "ipc_rejection.json"), JSON.stringify({ labelLength: log.scope.labelLength, cases }, null, 1) + "\n");
  app.exit(0);
});
