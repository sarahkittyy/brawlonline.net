/* eslint-disable */
/**
 * What electron-log 5.4.3 writes to main.log and to the console, under the launcher's own Electron
 * (its main process), for many kinds of log call and for the page's messages.
 *
 *   cd launcher
 *   node_modules/electron/dist/electron.exe src-tauri/crates/platform/tests/golden/electron_log.golden.js <an empty scratch folder>
 *   copy <scratch>/electron_log.json src-tauri/crates/platform/tests/golden/electron_log.json
 *
 * Nothing is written outside the scratch folder: userData is moved there first.
 */
const { app, ipcMain } = require("electron");
const fs = require("fs");
const path = require("path");
const util = require("util");

const scratch = path.resolve(process.argv[2] || "");
if (!process.argv[2] || !fs.existsSync(scratch)) {
  console.error("electron electron_log.golden.js <an empty scratch folder>");
  app.exit(2);
}
app.setPath("userData", path.join(scratch, "userData"));
app.setPath("sessionData", path.join(scratch, "userData"));
app.setAppLogsPath(path.join(scratch, "logs"));

const launcher = path.resolve(__dirname, "../../../../..");
require(path.join(launcher, "node_modules/ts-node")).register({ transpileOnly: true, project: path.join(launcher, "tsconfig.json") });
const { encode } = require(path.join(launcher, "src/tauri/codec.ts"));
const log = require(path.join(launcher, "node_modules/electron-log"));
const { serialize } = require(path.join(launcher, "node_modules/electron-log/src/node/transforms/object.js"));
// The page's side of a log call: its transport's own transform (serializeFn).
const rendererIpc = require(path.join(launcher, "node_modules/electron-log/src/renderer/lib/transports/ipc.js"))({});
const serializeFn = rendererIpc.transforms[0];

const logFile = path.join(scratch, "logs", "main.log");
log.transports.file.resolvePathFn = () => logFile;
log.transports.file.level = "silly";

// A fixed clock for the main process's own calls; a page's message carries its date.
const FIXED = new Date(2026, 11, 13, 10, 4, 5, 78);
const fields = (d) => ({
  year: d.getFullYear(),
  month: d.getMonth() + 1,
  day: d.getDate(),
  hour: d.getHours(),
  minute: d.getMinutes(),
  second: d.getSeconds(),
  millisecond: d.getMilliseconds(),
});
log.hooks.push((message) => (message.variables && message.variables.processType === "renderer" ? message : { ...message, date: FIXED }));

// The console transport's output, as console.info and its like would print it without a terminal.
let consoleCalls = [];
let lastConsoleMessage = null;
log.transports.console.writeFn = ({ message }) => {
  consoleCalls.push(util.format(...message.data));
};
log.hooks.push((message, transport, name) => {
  if (name === "console") {
    lastConsoleMessage = message;
  }
  return message;
});

// The ipc transport (on: the launcher is not packaged here) sends each message of the main process to
// every window; there is none here, so what it would send is kept.
let ipcSent = [];
log.dependencies.externalApi.sendIpc = (channel, message) => {
  if (channel !== "__ELECTRON_LOG_IPC__") {
    throw new Error(`ipc channel ${channel}`);
  }
  ipcSent.push(encode(message));
};
if (log.transports.ipc.level !== "silly") {
  throw new Error(`ipc transport level ${log.transports.ipc.level}`);
}

function readLog() {
  return fs.existsSync(logFile) ? fs.readFileSync(logFile, "utf8") : "";
}

// What a Rust caller passes for an argument (crates/platform/src/log/format.rs, Arg).
function createSerializer() {
  const seen = new WeakSet();
  return function (key, value) {
    if (typeof value === "object" && value !== null) {
      if (seen.has(value)) {
        return undefined;
      }
      seen.add(value);
    }
    return serialize(key, value);
  };
}
function callerArg(arg) {
  if (arg === undefined) {
    return { $arg: "undefined" };
  }
  if (arg instanceof Error) {
    return { $arg: "error", stack: arg.stack };
  }
  if (typeof arg === "bigint") {
    return { $arg: "bigint", v: String(arg) };
  }
  const text = JSON.stringify(arg, createSerializer());
  return text === undefined ? { $arg: "undefined" } : { $arg: "json", v: JSON.parse(text) };
}

const cases = [];
function record(name, level, scope, args, call) {
  const before = readLog();
  consoleCalls = [];
  lastConsoleMessage = null;
  ipcSent = [];
  log.transports.console.useStyles = false;
  call();
  const ipc = ipcSent.slice();
  const after = readLog();
  const consolePlain = consoleCalls.slice();
  let consoleAnsi = [];
  if (lastConsoleMessage) {
    consoleCalls = [];
    log.transports.console.useStyles = true;
    log.transports.console({ ...lastConsoleMessage, data: [...lastConsoleMessage.data] });
    consoleAnsi = consoleCalls.slice();
  }
  cases.push({
    name,
    level,
    scope,
    fileLevel: log.transports.file.level,
    labelLength: log.scope.labelLength,
    args: args.map(callerArg),
    file: after.startsWith(before) ? after.slice(before.length) : `MISMATCH ${after}`,
    console: consolePlain,
    consoleAnsi,
    ipc,
  });
}

function main(name, level, scope, ...args) {
  record(name, level, scope, args, () => {
    const logger = scope === null ? log : log.scope(scope);
    logger[level](...args);
  });
}

function error(name, message, stack) {
  const e = new Error(message);
  e.name = name;
  e.stack = stack;
  return e;
}

const deep = (n) => (n === 0 ? { leaf: [1, { end: true }] } : { [`level${n}`]: deep(n - 1), n });
const range = (n, f = (i) => i) => Array.from({ length: n }, (_, i) => f(i));
const STACK = "Error: Dolphin is not installed\n    at DolphinManager.launch (D:\\app\\main.js:10:15)\n    at async Object.handler (D:\\app\\main.js:20:5)";

// The main process made its scopes as it loaded; the longest is this one.
log.scope("replay_indexing_pool_manager");

// 1. One text.
main("plain", "info", null, "Found mainWindow after 3 tries.");
main("scoped", "info", "accounts", "Accounts API: https://brawlonline.net");
main("empty", "info", null, "");
main("placeholders alone", "info", null, "100% done %s %d %i %f %j %o %O %c %%");
main("several lines", "error", null, "Could not clear temp folder on startup due to:\n      EBUSY: resource busy");
main("unicode", "info", "social", "Pokémon Stadium ブロール 🎮 — “quoted” ‘single’");
main("long", "warn", "dolphin/manager", "x".repeat(300));
main("quotes", "info", null, "it's \"quoted\" `back` \\ slash");
main("tabs and returns", "info", null, "a\tb\rc\u0000d\u001be");
main("trailing space", "info", null, "ends with a space ");

// 2. Every level, with and without a scope.
for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
  main(`level ${level}`, level, null, `a ${level} line`);
  main(`level ${level} scoped`, level, "dolphin/manager", `a ${level} line`);
}
record("log.log", "info", null, ["log is info"], () => log.log("log is info"));
main("the longest scope", "info", "replay_indexing_pool_manager", "indexing");
main("a one-letter scope", "info", "x", "short");

// 3. Several arguments.
main("two texts", "info", null, "Handling file...", "C:\\replays\\game.brep");
main("three texts", "info", null, "a", "b", "c");
main("text and number", "info", null, "Dolphin exit code:", 0);
main("text and error", "error", null, "Could not close the netplay Dolphin on quit:", error("Error", "Dolphin is not installed", STACK));
main("error alone", "error", null, error("Error", "Dolphin is not installed", STACK));
main("error without frames", "error", "accounts", error("TypeError", "fetch failed", "TypeError: fetch failed"));
main("text and undefined", "warn", "dolphin/manager", "Dolphin exit signal:", undefined);
main("text and null", "info", null, "value:", null);
main("text and booleans", "info", null, "flags:", true, false);
main("number first", "info", null, 42, "after");
main("null first", "info", null, null, "after");
main("undefined alone", "info", null, undefined);
main("boolean alone", "info", null, false);
main("object first", "info", null, { a: 1 }, "after", { b: 2 });
main("array alone", "info", null, ["--flag", "C:\\Program Files\\Brawl Online\\Brawl Online.exe", "brawlonline://room/join?code=ABCD"]);
main("empty text first", "info", null, "", "after");
// A BigInt is left out: electron-log's console transport throws on it (JSON.stringify), so no line is written.
main("date", "info", null, "at", new Date(Date.UTC(2026, 11, 13, 9, 4, 5, 78)));
// (Not here: a number like 123456789012345680000, which the Rust side's JSON reader takes one step off.)
main("numbers", "info", null, 0, -0, 1.5, -2.25, 1e21, 1e-7, 9007199254740992, 0.1 + 0.2, 0.000001234, NaN, Infinity, -Infinity);

// 4. Placeholders with arguments.
main("%s text", "info", null, "%s is here", "who");
main("%s number", "info", null, "took %s ms", 12.5);
main("%s more", "info", null, "%s %s %s %s %s %s", null, undefined, true, { a: { b: 1 } }, [1, [2]], -0);
main("%d", "info", null, "%d %d %d %d %d %d %d", 42, "0x10", "12px", null, undefined, true, [5]);
main("%i", "info", null, "%i %i %i %i", "42.9px", 7.9, "x", -3.2);
main("%f", "info", null, "%f %f %f", "1.5e3x", "abc", 2);
main("%j", "info", null, "%j %j %j %j", { a: [1, "two", null] }, "text", undefined, 5);
main("%o and %O", "info", null, "%o and %O", { a: [1, 2, { b: { c: {} } }] }, { a: [1, 2, { b: { c: { d: 1 } } }] });
main("%o array", "info", null, "%o", [1, 2, 3]);
main("%O text", "info", null, "%O", "quoted");
main("%c with a style", "info", null, "%cstyled%c plain", "color: red; font-weight: bold", "color: unset", "after");
main("%c with a number", "info", null, "%cnot a style", 5, "after");
main("%c in a later text", "info", null, "first", "%csecond", "color: blue", "third");
main("%% with arguments", "info", null, "100%% of %s", "it", "extra");
main("percent at the end", "info", null, "50%", "more");
main("unknown placeholder", "info", null, "%x %y %s", "arg");
main("more placeholders than arguments", "info", null, "%s %s %s", "only");
main("more arguments than placeholders", "info", null, "%s", "a", "b", { c: 1 }, 2);
main("placeholder then error", "error", null, "Failed %s:", "launch", error("Error", "no", "Error: no\n    at x (y.js:1:1)"));

// 5. Objects and arrays.
main("empty", "info", null, {}, []);
main("flat object", "info", null, { id: 5, name: "Mario", ok: true, none: null });
main("keys", "info", null, { valid_key1: 1, "needs-quotes": 2, "with space": 3, 10: "ten", 2: "two", "": "empty", "it's": 4, __proto__x: 5, "01": 6 });
main("undefined and functions inside", "info", null, { a: undefined, b: [undefined, 1], c: function named(x) { return x; }, d: () => 1 });
main("nan inside", "info", null, { a: NaN, b: [Infinity, -0] });
// A Map, a Set and a Buffer are not here: Rust code has none to log. The page's are below.
main("date inside", "info", null, { at: new Date(Date.UTC(2020, 1, 29, 23, 59, 59, 999)) });
main("error inside", "info", null, { err: error("Error", "inside", "Error: inside\n    at a (b.js:1:1)"), list: [error("Error", "x", "Error: x")] });
main("to json", "info", null, { toJSON: () => ({ replaced: true }) });
for (let n = 0; n <= 7; n++) {
  main(`depth ${n}`, "info", null, deep(n));
}
main("nested arrays", "info", null, [[[[[[[["deep"]]]]]]]]);
main("wide object", "info", null, { first: "a".repeat(20), second: "b".repeat(20), third: "c".repeat(20), fourth: "d".repeat(20) });
main("exactly at the break", "info", null, { k: "a".repeat(58) }, { k: "a".repeat(59) }, { k: "a".repeat(60) }, { k: "a".repeat(61) });
main("long text inside", "info", null, { text: "word ".repeat(30) });
main("lines inside", "info", null, { text: "first line\nsecond line that is long enough to be split\nthird\n", short: "a\nb" });
main("quotes inside", "info", null, ["it's", 'say "hi"', "both ' and \"", "all ' \" `", "tpl ' \" ${x}", "back\\slash", "ctl\u0001\u007f\u009f\u00a0"]);
main("7 numbers", "info", null, range(7));
main("26 numbers", "info", null, range(26, (i) => i * 37));
main("100 numbers", "info", null, range(100, (i) => i * i));
main("101 numbers", "info", null, range(101));
main("250 numbers", "info", null, range(250));
main("negative and fractions", "info", null, [-1, 2.5, 300, -4000.25, 5, 6, 7, 8, 9]);
main("7 texts", "info", null, range(7, (i) => `item${i}`));
main("30 texts", "info", null, range(30, (i) => "x".repeat(i % 9)));
main("mixed list", "info", null, [1, "two", 3, null, true, 6, 7, 8]);
main("7 long texts", "info", null, range(7, (i) => `C:\\Users\\player\\Documents\\Brawl Online\\replays\\Game_${i}.brep`));
main("7 objects", "info", null, range(7, (i) => ({ id: i })));
main("list of lists", "info", null, range(8, (i) => range(i)));
main("wide characters", "info", null, ["ブロール", "é", "🎮", "ｆｕｌｌ", "a", "b", "c"]);
main("objects in a list", "info", null, [{ player: "A", stocks: 3 }, { player: "B", stocks: 0 }]);
main("a session", "info", "accounts/sessions", "Signed in", { uid: "u_123", displayName: "Player One", connectCode: "PLAY#123", roles: ["writer"], latestVersion: "0.2.48" });
main("a ticket", "info", "dolphin/manager", "Ticket:", {
  mode: "ranked",
  players: [{ code: "AAAA#1", port: 1, character: 12, stage: null }, { code: "BBBB#2", port: 2, character: 3, stage: null }],
  rules: { stocks: 3, time: 8, stages: { starters: [1, 2, 33, 13, 19], counterpicks: [46, 25, 3, 14, 12] }, items: [] },
  server: { host: "mm.brawlonline.net", port: 43113 },
});
main("long text over the limit", "info", null, { text: "y".repeat(10010) });
main("text then object with text", "info", null, "argv", ["electron.exe", "--remote-debugging-port=9334", "."]);

// 6. The file's level.
log.transports.file.level = "warn";
main("filtered info", "info", "accounts", "not in the file");
main("filtered verbose", "verbose", null, "not in the file");
main("passes warn", "warn", "accounts", "in the file");
main("passes error", "error", null, "in the file");
log.transports.file.level = "info";
main("info passes info", "info", null, "in the file");
main("debug filtered at info", "debug", null, "not in the file");
log.transports.file.level = "silly";

// 7. The page's messages.
const rendererCases = [];
let rendererClock = Date.UTC(2026, 11, 13, 9, 4, 6, 0);
function renderer(name, level, scope, ...args) {
  const date = new Date((rendererClock += 1234));
  // The page's logger: Logger.processMessage's message, through the ipc transport's serializeFn.
  const raw = { data: args, date, level, logId: "default", variables: { processType: "renderer" } };
  if (scope !== null) {
    raw.scope = scope;
  }
  const sent = serializeFn({ data: raw, transport: rendererIpc });
  const before = readLog();
  consoleCalls = [];
  ipcSent = [];
  log.transports.console.useStyles = false;
  ipcMain.emit("__ELECTRON_LOG__", {}, structuredClone(sent));
  const after = readLog();
  rendererCases.push({
    name,
    message: encode(sent),
    millis: date.getTime(),
    time: fields(date),
    labelLength: log.scope.labelLength,
    fileLevel: log.transports.file.level,
    file: after.startsWith(before) ? after.slice(before.length) : `MISMATCH ${after}`,
    console: consoleCalls.slice(),
    ipc: ipcSent.slice(),
  });
}
renderer("page plain", "info", null, "The page is up");
renderer("page scoped", "warn", "ipc", "No handler for", "someChannel");
renderer("page error object", "error", null, "Request failed", error("Error", "Network Error", "Error: Network Error\n    at XMLHttpRequest.onerror (app://launcher/renderer.js:2:3)"));
renderer("page object", "info", "social", "friends", { online: [{ uid: "u1", name: "A" }], count: 1, at: new Date(Date.UTC(2026, 0, 2, 3, 4, 5, 6)) });
renderer("page undefined", "info", null, "value", undefined, null, NaN, -0, Infinity);
renderer("page undefined inside", "info", null, { a: undefined, b: [undefined, 2], c: NaN });
renderer("page map and set", "info", null, new Map([["k", new Set([1, 2])], [5, "five"]]), new Set(["a"]));
renderer("page map inside", "info", "social", "state", { friends: new Map([["u1", { name: "A" }]]), seen: new Set(["u1"]), list: [new Map()] });
renderer("page deep", "info", null, deep(6));
renderer("page function and symbol", "info", null, function f() {}, Symbol("s"));
renderer("page bytes", "info", null, new Uint8Array([1, 2, 255]));
renderer("page placeholders", "info", null, "%s scored %d", "A", 3, "extra");
renderer("page styles", "info", null, "%cReact%c ready", "color: blue", "color: unset");
renderer("page verbose", "verbose", "ipc", "detail");
renderer("page unknown level", "notice", null, "a level of its own");
renderer("page long scope", "info", "a_scope_longer_than_any_of_the_main_process", "widens the padding");
renderer("page after the long scope", "info", "ipc", "padded to the new longest");
main("main after the long scope", "info", "accounts", "padded too");
main("main unscoped after the long scope", "warn", null, "padded too");
log.transports.file.level = "warn";
renderer("page filtered", "info", null, "not in the file");
renderer("page unknown level passes", "notice", null, "in the file as info");
log.transports.file.level = "silly";

// The page's own error report (window.onerror and unhandledrejection, when the page catches them).
const errorCases = [];
function pageError(name, message, frames) {
  const before = readLog();
  ipcSent = [];
  ipcMain.emit("__ELECTRON_LOG__", {}, structuredClone(message));
  let file = readLog().slice(before.length);
  let ipc = ipcSent.slice();
  if (!frames) {
    // The Error is made in the main process: its stack's frames are electron-log's own files.
    file = file.split(/\r?\n {4}at /)[0] + require("os").EOL;
    ipc = ipc.map((sent) => ({ ...sent, data: sent.data.map((item) => (typeof item === "string" ? item.split(/\n {4}at /)[0] : item)) }));
  }
  errorCases.push({ name, message: encode(message), file, ipc });
}
log.errorHandler.setOptions({ showDialog: false });
pageError("error with a stack", { cmd: "errorHandler", error: { message: "boom", stack: "Error: boom\n    at page.js:1:1", name: "Error" }, errorName: "Unhandled", logId: "default", showDialog: false }, true);
pageError("rejection", { cmd: "errorHandler", error: { message: "later", stack: "TypeError: later\n    at async page.js:2:2", name: "TypeError" }, errorName: "Unhandled rejection", logId: "default", showDialog: false }, true);
pageError("no error name", { cmd: "errorHandler", error: { message: "boom", stack: "Error: boom\n    at page.js:1:1" }, showDialog: false }, true);
pageError("no stack", { cmd: "errorHandler", error: { message: "no stack" }, errorName: "Unhandled", showDialog: false }, false);
pageError("no message", { cmd: "errorHandler", error: { code: 5, list: [1, "two"] }, errorName: "Unhandled", showDialog: false }, false);
pageError("a text", { cmd: "errorHandler", error: "just a text", errorName: "Unhandled", showDialog: false }, false);
pageError("nothing", { cmd: "errorHandler", errorName: "Unhandled", showDialog: false }, false);

// Messages of the page that are not its logger's (no processType "renderer", as window.__electronLog.log
// sends them) go back to the pages as the main process's; and what the ipc transport makes of data
// deeper than its depth.
const ipcCases = [];
function pageIpc(name, message) {
  ipcSent = [];
  ipcMain.emit("__ELECTRON_LOG__", {}, structuredClone(message));
  ipcCases.push({ name, page: encode(message), ipc: ipcSent.slice() });
}
pageIpc("page call without variables", { data: ["direct", { a: { b: { c: { d: 1 } } } }], level: "info" });
pageIpc("page call with a date", { data: ["dated"], level: "warn", date: FIXED.toISOString(), extra: [1, new Map([["k", 1]])] });
pageIpc("page call with variables", { level: "notice", variables: { processType: "worker", more: 1, 2: "two" }, data: [undefined, NaN, error("Error", "e", "Error: e\n    at page.js:3:3")], logId: "default", scope: "page" });
pageIpc("page call with text variables", { data: ["t"], level: "info", variables: "ab" });
pageIpc("page call with list variables", { data: ["l"], level: "info", variables: ["x", "y"] });
function mainIpc(name, level, scope, ...args) {
  ipcSent = [];
  (scope === null ? log : log.scope(scope))[level](...args);
  ipcCases.push({ name, level, scope, args: args.map(callerArg), ipc: ipcSent.slice() });
}
mainIpc("proto key", "info", null, JSON.parse('{"__proto__":{"a":1},"b":2,"__proto__x":3}'), JSON.parse('{"o":{"__proto__":5}}'));
mainIpc("falsy and deep", "info", "accounts", 0, "", false, null, [[[[1]]], [], {}], { a: [{ b: [] }], e: {}, z: 0 });
mainIpc("index keys", "warn", null, { b: 1, 10: { 3: { x: 1 } }, 2: 2, a: [{}] });
log.transports.file.level = "warn";
mainIpc("not filtered by the file's level", "debug", null, "still sent");
log.transports.file.level = "silly";

// 8. Rotation: main.log past maxSize becomes main.old.log.
const rotation = { maxSize: 600, lines: [] };
const rotatedFile = path.join(scratch, "rotation", "main.log");
log.transports.file.resolvePathFn = () => rotatedFile;
log.transports.file.maxSize = rotation.maxSize;
for (let i = 0; i < 25; i++) {
  const text = `line ${i} ${"#".repeat((i * 7) % 60)}`;
  rotation.lines.push(text);
  log.scope("dolphin/manager").info(text);
}
rotation.main = fs.readFileSync(rotatedFile, "utf8");
rotation.old = fs.readFileSync(path.join(scratch, "rotation", "main.old.log"), "utf8");
rotation.labelLength = log.scope.labelLength;

// The same with main.old.log's name taken by a folder: the file cannot be renamed, and only its end is kept.
const blocked = { maxSize: 600 };
const blockedFile = path.join(scratch, "blocked", "main.log");
fs.mkdirSync(path.join(scratch, "blocked", "main.old.log", "inside"), { recursive: true });
log.transports.file.resolvePathFn = () => blockedFile;
const realConsoleWarn = console.warn;
const realConsoleError = console.error;
console.warn = () => {};
console.error = () => {};
for (const text of rotation.lines) {
  log.scope("dolphin/manager").info(text);
}
console.warn = realConsoleWarn;
console.error = realConsoleError;
blocked.main = fs.readFileSync(blockedFile, "utf8");

// 9. The page's question (ipcRenderer.invoke).
log.transports.file.resolvePathFn = () => logFile;
log.transports.file.maxSize = 1024 * 1024;
const invokeHandler = ipcMain._invokeHandlers.get("__ELECTRON_LOG__");
const invokes = [];
for (const payload of [{ cmd: "getOptions" }, { cmd: "getOptions", logId: "default" }, { cmd: "other" }, {}]) {
  const before = readLog();
  ipcSent = [];
  const answer = invokeHandler({}, structuredClone(payload));
  invokes.push({ payload, answer: encode(answer), file: readLog().slice(before.length), ipc: ipcSent.slice() });
}

fs.writeFileSync(
  path.join(scratch, "electron_log.json"),
  JSON.stringify(
    {
      electronLog: require(path.join(launcher, "node_modules/electron-log/package.json")).version,
      electron: process.versions.electron,
      node: process.versions.node,
      platform: process.platform,
      eol: require("os").EOL,
      time: fields(FIXED),
      fixedMillis: FIXED.getTime(),
      cases,
      rendererCases,
      errorCases,
      ipcCases,
      rotation,
      blocked,
      invokes,
    },
    null,
    1,
  ),
);
app.exit(0);
