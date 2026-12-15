/* eslint-disable */
/**
 * The `updateSettings` endpoint with payloads of every shape the page could send, for the Rust test
 * `update_payload_golden`: the real SettingsManager on a real Settings file in a scratch folder, its
 * handler registered through the real utils/ipc.ts as setup.ts registers it (setup.ts's other work
 * needs the Dolphin manager: the handler's three lines are written out here). Per case: the answer
 * (or the rejection's text), what the windows were told, the Settings file once saved, and `get()`.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/settings/tests/golden/update_payload.golden.ts > src-tauri/crates/settings/tests/golden/update_payload.json
 *
 * Payloads are written as the bridge sends them (src/tauri/codec.ts) and decoded by its `decode`
 * (no payload at all is `undefined`). The scratch folder is written `<root>`. Made on Windows.
 */
import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

import { enc, fake, launcher, standInForElectron } from "./support";

// (PPO_SETTINGS_SCRATCH: where the scratch folder goes; the system's temporary folder by default.)
const scratch = process.env.PPO_SETTINGS_SCRATCH ?? os.tmpdir();
fs.mkdirSync(scratch, { recursive: true });
const root = fs.mkdtempSync(path.join(scratch, "ppo-settings-payload-"));
fake.paths.home = path.join(root, "home");
fake.paths.documents = path.join(root, "home", "Documents");

const req = standInForElectron();
const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<unknown>>();
const standInLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  const loaded = standInLoad.call(this, request, ...rest);
  if (request === "electron") {
    return {
      ...loaded,
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
        on: () => undefined,
      },
    };
  }
  return loaded;
};
const { SettingsManager } = req("./settings_manager");
const { ipc_updateSettings } = req("./ipc");
// (What the windows are told in the bridge's form: a Map, a Set or bytes the page sent as its list are told as they are.)
const { decode, encode } = require(path.join(launcher, "src", "tauri", "codec"));

const CASES: { name: string; payload: unknown }[] = [
  { name: "one update", payload: { updates: [{ key: "potatoMode", value: true }] } },
  { name: "no payload", payload: { $ppo: "undefined" } },
  { name: "payload null", payload: null },
  { name: "no updates", payload: {} },
  { name: "updates null", payload: { updates: null } },
  { name: "updates a number", payload: { updates: 5 } },
  { name: "updates true", payload: { updates: true } },
  { name: "updates NaN", payload: { updates: { $ppo: "number", v: "NaN" } } },
  { name: "updates one update, not in a list", payload: { updates: { key: "potatoMode", value: true } } },
  { name: "updates a date", payload: { updates: { $ppo: "date", v: 0 } } },
  { name: "an empty list", payload: { updates: [] } },
  { name: "a null after a change", payload: { updates: [{ key: "enableMusic", value: false }, null] } },
  { name: "an undefined after a change", payload: { updates: [{ key: "rootSlpPath", value: "x" }, { $ppo: "undefined" }] } },
  { name: "a null first", payload: { updates: [null, { key: "enableJukebox", value: false }] } },
  { name: "an update without a value", payload: { updates: [{ key: "launchGameOnPlay" }] } },
  { name: "a BigInt beside", payload: { updates: [{ key: "potatoMode", value: false }], extra: { $ppo: "bigint", v: "1" } } },
  { name: "updates keyed", payload: { updates: [{ value: 1, key: "inputDelay" }], more: 1 } },
  { name: "updates a text", payload: { updates: "ab" } },
  { name: "updates an empty text", payload: { updates: "" } },
  { name: "updates a Map", payload: { updates: { $ppo: "map", v: [["potatoMode", true]] } } },
  { name: "updates a Set", payload: { updates: { $ppo: "set", v: [{ key: "potatoMode", value: true }] } } },
  { name: "updates bytes", payload: { updates: { $ppo: "bytes", t: "Uint8Array", v: "AQI=" } } },
  { name: "updates empty bytes", payload: { updates: { $ppo: "bytes", t: "Uint8Array", v: "" } } },
  { name: "updates an ArrayBuffer", payload: { updates: { $ppo: "bytes", t: "ArrayBuffer", v: "AQI=" } } },
  { name: "a key that is a number", payload: { updates: [{ key: 5, value: 1 }] } },
  { name: "a key that is null", payload: { updates: [{ key: null, value: 1 }] } },
  { name: "an update without a key", payload: { updates: [{ value: 1 }] } },
  { name: "a key that is a list", payload: { updates: [{ key: ["potatoMode"], value: true }] } },
  { name: "an update that is a number", payload: { updates: [5] } },
  { name: "an update that is a text", payload: { updates: ["potatoMode"] } },
  { name: "an update that is a list", payload: { updates: [["potatoMode", true]] } },
  // RegExps, wrapper objects and objects that contain themselves (`{ $ppo: "ref", v }` names the v-th object
  // the value is inside of, from the outermost: the payload is 0, `updates` 1, an update 2, its value 3).
  { name: "a key that is a RegExp", payload: { updates: [{ key: { $ppo: "regexp", source: "a.b", flags: "gi" }, value: 1 }] } },
  { name: "a key that is a String object", payload: { updates: [{ key: { $ppo: "stringObject", v: "potatoMode" }, value: true }] } },
  { name: "a key that is a Number object", payload: { updates: [{ key: { $ppo: "numberObject", v: 1 }, value: 1 }] } },
  { name: "a key that is a BigInt object", payload: { updates: [{ key: { $ppo: "bigintObject", v: { $ppo: "bigint", v: "1" } }, value: 1 }] } },
  { name: "a value that is a RegExp", payload: { updates: [{ key: "rootSlpPath", value: { $ppo: "regexp", source: "x", flags: "" } }] } },
  { name: "a value that is a Boolean object", payload: { updates: [{ key: "potatoMode", value: { $ppo: "booleanObject", v: false } }] } },
  { name: "a value that is a String object", payload: { updates: [{ key: "rootSlpPath", value: { $ppo: "stringObject", v: "x" } }] } },
  { name: "a value that contains itself", payload: { updates: [{ key: "extra", value: { k: 1, self: { $ppo: "ref", v: 3 } } }] } },
  { name: "an update that contains itself", payload: { updates: [{ key: "potatoMode", value: true, self: { $ppo: "ref", v: 2 } }] } },
  { name: "updates a RegExp", payload: { updates: { $ppo: "regexp", source: "ab", flags: "" } } },
  { name: "updates a String object", payload: { updates: { $ppo: "stringObject", v: "ab" } } },
];

async function main() {
  const out: unknown[] = [];
  for (const [index, c] of CASES.entries()) {
    const dir = path.join(root, `profile-${index}`);
    fs.mkdirSync(dir, { recursive: true });
    fake.paths.userData = dir;
    handlers.clear();
    const manager = new SettingsManager();
    ipc_updateSettings.main!.handle(async ({ updates }: any) => {
      await manager.updateSettings(updates);
      return { success: true };
    });
    fake.sent.length = 0;
    let answer: unknown;
    try {
      const payload = decode(c.payload);
      const answered: any = await handlers.get("updateSettings")!({}, payload);
      answer = { result: enc(answered.result) };
    } catch (err) {
      answer = { error: String(err) };
    }
    await manager.whenSaved();
    const file = path.join(dir, "Settings");
    out.push({
      name: c.name,
      payload: c.payload,
      answer,
      told: fake.sent.map((sent) => ({ channel: sent.channel, payload: encode(sent.payload) })),
      file: fs.existsSync(file) ? fs.readFileSync(file, "utf8") : null,
      get: encode(manager.get()),
    });
  }
  fs.rmSync(root, { recursive: true, force: true });
  const text = JSON.stringify({ cases: out }, null, 1).split(JSON.stringify(root).slice(1, -1)).join("<root>");
  process.stdout.write(`${text}\n`);
}
void main();
