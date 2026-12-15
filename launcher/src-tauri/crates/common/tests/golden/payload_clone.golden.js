/* eslint-disable */
/**
 * What a handler of the launcher's main process is given for each kind of value the page can pass,
 * in both launchers:
 *
 * - "page": Electron 34 as the launcher runs it (a preload with contextIsolation, the value passed by
 *   the page through contextBridge to a function of the preload's, which gives it to
 *   ipcRenderer.invoke): what ipcMain.handle's listener receives, or the page's rejection.
 * - "preload": the same value made in the preload itself (as api.ts makes its payloads), then
 *   ipcRenderer.invoke: the structured clone alone.
 * - "wire": the Tauri launcher's bridge (src/tauri/bridge, its contextBridge and invoke, the real
 *   code, run here with a stand-in for Tauri's invoke that answers null): the JSON Tauri carries to
 *   the Rust side as the call's payload, and the page's rejection if there is one; "preloadWire" the
 *   same for the value made in the preload.
 * - "hash" (in "page" and "preload"): what utils/ipc.ts's hash of the payload, which every endpoint
 *   runs after its handler, throws.
 *
 * tests/payload_clone.rs reads each wire value as the handler gets it and describes it as `describe`
 * below does; it must be the "page" answer.
 *
 *   cd launcher
 *   node_modules/electron/dist/electron.exe src-tauri/crates/common/tests/golden/payload_clone.golden.js <an empty scratch folder>
 *   copy <scratch>/payload_clone.json src-tauri/crates/common/tests/golden/payload_clone.json
 *
 * Nothing is written outside the scratch folder: userData is moved there first.
 */
const { app, BrowserWindow, ipcMain } = require("electron");
const fs = require("fs");
const path = require("path");

const scratch = path.resolve(process.argv[2] || "");
if (!process.argv[2] || !fs.existsSync(scratch)) {
  console.error("electron payload_clone.golden.js <an empty scratch folder>");
  app.exit(2);
}
app.setPath("userData", path.join(scratch, "userData"));
app.setPath("sessionData", path.join(scratch, "userData"));
app.setAppLogsPath(path.join(scratch, "logs"));

// Each case is the source of a value, evaluated where the value is made (the page, the preload, here).
const CASES = [
  ["no argument", null],
  ["undefined", "undefined"],
  ["null", "null"],
  ["true", "true"],
  ["0", "0"],
  ["-0", "-0"],
  ["NaN", "NaN"],
  ["Infinity", "-Infinity"],
  ["text", "'text'"],
  ["lone surrogate", "'a\\ud800b'"],
  ["BigInt", "12345678901234567890n"],
  ["BigInt 0", "0n"],
  ["BigInt in a list", "[1, -2n]"],
  ["BigInt in a Map", "new Map([[1n, 2n]])"],
  ["BigInt in a Set field", "({ s: new Set([1n]) })"],
  ["lone surrogate key", "({ 'k\\udc00': 1 })"],
  ["Date", "new Date(1734048000000)"],
  ["invalid Date", "new Date(NaN)"],
  ["Map", "new Map([['k', 1], [2, undefined], [null, null]])"],
  ["Set", "new Set([1, 'a', undefined, null])"],
  ["Uint8Array", "new Uint8Array([0, 1, 254, 255])"],
  ["Float32Array", "new Float32Array([1.5, -2])"],
  ["subarray", "new Uint8Array([1, 2, 3]).subarray(1)"],
  ["ArrayBuffer", "new ArrayBuffer(2)"],
  ["DataView", "new DataView(new ArrayBuffer(3))"],
  ["BigInt64Array", "new BigInt64Array([1n, -1n])"],
  ["hole", "[1, , 3]"],
  ["only a hole", "[, ]"],
  ["Array(3)", "new Array(3)"],
  ["undefined in a list", "[undefined, null]"],
  ["list with a key", "Object.assign([1], { extra: 2 })"],
  ["undefined field", "({ a: undefined, b: null })"],
  ["numbers JSON lacks", "({ n: NaN, z: -0, i: -Infinity })"],
  ["BigInt field", "({ big: 1n })"],
  ["Date field", "({ when: new Date(5) })"],
  ["nested undefined", "({ nested: { deep: [undefined, { u: undefined, n: null }] } })"],
  ["index keys", "({ 2: 'b', 1: 'a', x: 'c' })"],
  ["no prototype", "Object.assign(Object.create(null), { k: 1 })"],
  ["own __proto__", "JSON.parse('{\"__proto__\": 1}')"],
  ["own $ppo", "({ $ppo: 'undefined' })"],
  ["class", "new (class P { constructor() { this.x = 1; } double() { return 2; } })()"],
  ["getter", "({ get g() { return 1; } })"],
  ["Error", "new Error('boom')"],
  ["TypeError", "new TypeError('bad')"],
  ["Error with a field", "Object.assign(new Error('e'), { code: 'X' })"],
  ["Error field", "({ err: new RangeError('r') })"],
  ["RegExp", "/a/g"],
  ["Boolean object", "new Boolean(false)"],
  ["String object", "new String('s')"],
  ["function", "() => 1"],
  ["method field", "({ f() { return 1; }, k: 1 })"],
  ["function in a list", "[() => 1]"],
  ["symbol", "Symbol('s')"],
  ["symbol field", "({ s: Symbol('s'), k: 1 })"],
  ["symbol key", "({ [Symbol('s')]: 1, k: 1 })"],
  ["symbol in a list", "[Symbol('s')]"],
  ["shared object", "(() => { const s = { k: 1 }; return { a: s, b: s }; })()"],
  ["cycle", "(() => { const o = { k: 1 }; o.self = o; return o; })()"],
  ["Number object", "new Number(-0)"],
  ["BigInt object", "Object(5n)"],
  ["wrapper with a field", "({ s: Object.assign(new String('ab'), { x: 1 }), r: Object.assign(/b/y, { lastIndex: 3 }) })"],
  ["cycle in a list", "(() => { const a = [1]; a.push(a); return a; })()"],
  ["cycle through a Map", "(() => { const o = { k: 1 }; o.m = new Map([['o', o]]); return o; })()"],
  ["deep cycle", "(() => { const o = { a: { b: [{ c: {} }] } }; o.a.b[0].c.d = o.a; return o; })()"],
  ["long cycle", "(() => { const o = { a: { b: { c: { d: { e: {} } } } } }; o.a.b.c.d.e.f = o; return o; })()"],
  ["cycle after a BigInt", "(() => { const o = { b: 1n }; o.self = o; return o; })()"],
  ["shared cycle", "(() => { const s = { k: 1 }; s.up = s; return { a: s, b: [s] }; })()"],
];

/** A value as a handler sees it, in JSON (see tests/payload_clone.rs for the same in Rust). */
function describe(v, seen = new Set()) {
  if (v === undefined) return "undefined";
  if (v === null) return "null";
  switch (typeof v) {
    case "boolean":
      return { boolean: v };
    case "number":
      return { number: Object.is(v, -0) ? "-0" : String(v) };
    case "string":
      return { string: v.toWellFormed() === v ? v : `${v.toWellFormed()} (not well formed)` };
    case "bigint":
      return { bigint: String(v) };
    case "symbol":
      return "symbol";
    case "function":
      return "function";
  }
  if (seen.has(v)) return "seen";
  seen.add(v);
  try {
    if (v instanceof Date) return { date: String(v.getTime()) };
    if (v instanceof Map) return { map: [...v.entries()].map(([k, x]) => [describe(k, seen), describe(x, seen)]) };
    if (v instanceof Set) return { set: [...v.values()].map((x) => describe(x, seen)) };
    if (v instanceof Error) {
      const out = { error: v.name, message: v.message };
      const own = Object.keys(v);
      if (own.length) out.keys = own;
      return out;
    }
    if (v instanceof ArrayBuffer || ArrayBuffer.isView(v)) {
      const bytes = v instanceof ArrayBuffer ? new Uint8Array(v) : new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
      return { bytes: v.constructor.name, hex: Buffer.from(bytes).toString("hex") };
    }
    if (Array.isArray(v)) {
      const items = [];
      for (let i = 0; i < v.length; i++) items.push(i in v ? describe(v[i], seen) : "hole");
      const out = { array: items };
      const extra = Object.keys(v).filter((k) => !/^(0|[1-9][0-9]*)$/.test(k));
      if (extra.length) out.extra = extra.map((k) => [k, describe(v[k], seen)]);
      return out;
    }
    const proto = Object.getPrototypeOf(v);
    const out = { object: Object.keys(v).map((k) => [k, describe(v[k], seen)]) };
    if (proto !== Object.prototype) out.proto = proto === null ? "null" : proto.constructor.name;
    return out;
  } finally {
    seen.delete(v);
  }
}

// ---- The Tauri launcher's bridge, run here: what it hands Tauri's invoke for each value. ----
const launcher = path.resolve(__dirname, "../../../../..");
require(path.join(launcher, "node_modules/ts-node")).register({ transpileOnly: true, project: path.join(launcher, "tsconfig.json") });
let sentToTauri = null;
globalThis.window = {
  __PPO_BRIDGE_START__: { platform: "win32", cwd: launcher, driveCwds: {}, syncUrl: "", invokeKey: "" },
  __TAURI_INTERNALS__: {
    invoke: async (command, args) => {
      // Tauri writes the call's arguments with JSON.stringify.
      sentToTauri = { command, args: JSON.parse(JSON.stringify(args)) };
      return { native: true, value: null };
    },
    transformCallback: () => 0,
    unregisterCallback: () => {},
  },
};
const bridge = require(path.join(launcher, "src/tauri/bridge/electron.ts"));
bridge.contextBridge.exposeInMainWorld("probe", {
  echo: (value) => bridge.ipcRenderer.invoke("echo", value),
  echoNone: () => bridge.ipcRenderer.invoke("echo"),
});

/** From the page through the bridge's contextBridge, or (`preload`) straight to its ipcRenderer. */
async function viaBridge(source, preload) {
  sentToTauri = null;
  let rejected = null;
  try {
    const value = source === null ? undefined : new Function(`return (${source});`)();
    if (preload) {
      await (source === null ? bridge.ipcRenderer.invoke("echo") : bridge.ipcRenderer.invoke("echo", value));
    } else {
      await (source === null ? window.probe.echoNone() : window.probe.echo(value));
    }
  } catch (err) {
    rejected = `${err.name}: ${err.message}`;
  }
  const out = {};
  if (sentToTauri) {
    if (sentToTauri.command !== "ipc_invoke" || sentToTauri.args.channel !== "echo") {
      throw new Error(`the bridge sent ${JSON.stringify(sentToTauri)}`);
    }
    out.payload = "payload" in sentToTauri.args ? sentToTauri.args.payload : "absent";
  }
  if (rejected) out.rejected = rejected;
  return out;
}

// ---- Electron itself. ----
const PRELOAD = `
const { contextBridge, ipcRenderer } = require("electron");
contextBridge.exposeInMainWorld("probe", {
  echo: (value) => ipcRenderer.invoke("echo", value),
  echoNone: () => ipcRenderer.invoke("echo"),
  local: (source) => ipcRenderer.invoke("echo", new Function("return (" + source + ");")()),
  localNone: () => ipcRenderer.invoke("echo"),
});
`;

// utils/ipc.ts's hash of the payload, after the handler: whether it throws.
function toJSONPreservingUndefined(data) {
  return JSON.stringify(data || {}, (_, v) => (v === undefined ? "__undefined" : v)).replace(/"__undefined"/g, "undefined");
}

let received = null;
ipcMain.handle("echo", (_event, ...args) => {
  received = { count: args.length, value: args.length ? describe(args[0]) : "nothing" };
  try {
    toJSONPreservingUndefined(args[0]);
  } catch (err) {
    received.hash = `${err.name}: ${err.message}`;
  }
  return null;
});

async function inElectron(win, call) {
  received = null;
  const outcome = await win.webContents.executeJavaScript(
    `(async () => { try { await ${call}; return null; } catch (err) { return { rejected: err.name + ": " + err.message }; } })()`,
  );
  if (outcome) return outcome;
  if (!received) throw new Error(`no call for ${call}`);
  return received;
}

app.whenReady().then(async () => {
  fs.writeFileSync(path.join(scratch, "preload.js"), PRELOAD);
  fs.writeFileSync(path.join(scratch, "page.html"), "<!doctype html><title>probe</title>");
  const win = new BrowserWindow({
    show: false,
    webPreferences: { preload: path.join(scratch, "preload.js"), sandbox: false, backgroundThrottling: false },
  });
  await win.loadFile(path.join(scratch, "page.html"));
  const out = [];
  for (const [name, source] of CASES) {
    const page = await inElectron(win, source === null ? "window.probe.echoNone()" : `window.probe.echo(${source})`);
    const preload = await inElectron(
      win,
      source === null ? "window.probe.localNone()" : `window.probe.local(${JSON.stringify(source)})`,
    );
    out.push({ name, source, page, preload, wire: await viaBridge(source, false), preloadWire: await viaBridge(source, true) });
  }
  // A golden file holds well-formed text only (serde_json refuses a lone surrogate's escape), and no
  // stack of this script's own (an error's stack is cut to its first line).
  const written = (key, v) => {
    if (typeof v === "string" && !v.isWellFormed()) return `${v.toWellFormed()} (not well formed)`;
    if (v && typeof v === "object" && v.$ppo === "error" && typeof v.stack === "string") {
      return { ...v, stack: v.stack.split("\n")[0] };
    }
    return v;
  };
  const fixedKeys = (v) =>
    v && typeof v === "object"
      ? Array.isArray(v)
        ? v.map(fixedKeys)
        : Object.fromEntries(
            Object.entries(v).map(([k, x]) => [k.isWellFormed() ? k : `${k.toWellFormed()} (not well formed)`, fixedKeys(x)]),
          )
      : v;
  fs.writeFileSync(
    path.join(scratch, "payload_clone.json"),
    JSON.stringify(fixedKeys({ electron: process.versions.electron, cases: out }), written, 1) + "\n",
  );
  app.exit(0);
});
