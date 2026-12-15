# ppo-ipc: payloads as a handler gets them

Electron 34 gives `ipcMain.handle`'s listener a structured clone of what the page passed (through
contextBridge, then `ipcRenderer.invoke`). The Tauri launcher's bridge (src/tauri/codec.ts) writes
the value as JSON with `{"$ppo": ...}` tags, Tauri carries it to `ipc_invoke`, and the registry
gives it to the handler.

Where a value was lost: `js::plain`, which `Registry::handle` runs before a typed handler reads the
payload, makes `undefined` null at the top, drops a property that is `undefined`, and makes an
`undefined` list item null. A handler registered with `Registry::handle_wire` gets the bridge's
value as it came (read it with `ppo_common::js_value::JsValue::from_wire`), so it tells them apart.
`handle` is unchanged.

A typed payload (`handle`) with an `Option` field: a property that is `undefined` and one that is
`null` both read `None` (plain drops the first and keeps the second as null; serde reads both as
None). A handler that has to tell them apart uses `handle_wire`.

| value the page passes | Electron's handler gets | port before | port now (`handle_wire`) |
|---|---|---|---|
| no argument | `undefined` (no argument) | null | undefined |
| `undefined` | `undefined` | null | undefined |
| `null` | `null` | null (same as undefined) | null |
| `{ a: undefined }` | key `a`, value undefined | `{}` | key `a`, undefined |
| `[1, , 3]` from the page | `[1, undefined, 3]` (contextBridge fills the hole) | `[1, null, 3]` | `[1, undefined, 3]` |
| a hole made in the preload | a hole | null | undefined (no holes in `JsValue`) |
| `NaN`, `-0`, `Infinity` | the number | the number (tagged) | the same |
| BigInt | the BigInt; utils/ipc.ts's hash then throws "Do not know how to serialize a BigInt" (not for a falsy payload such as `0n` alone, `payload \|\| {}`) | tagged; payload readers threw for `0n` alone too | tagged; the readers' `hashed` skip a falsy payload and an empty BigInt64Array |
| Date (also invalid) | a Date | tagged | the same |
| Map, Set | Map, Set | tagged | the same |
| typed arrays, ArrayBuffer, DataView | the same kind | tagged | the same |
| Error | an Error (name becomes "Error" through contextBridge) | tagged | the same |
| function, symbol (value, field, list item) | the call rejects "An object could not be cloned." | rejected "Error invoking remote method '<channel>': Error: An object could not be cloned." | rejects "An object could not be cloned." |
| symbol key | dropped | dropped | dropped |
| lone surrogate in a text or key | the text as it is | the whole call failed ("unexpected end of hex escape") | U+FFFD in its place (a Rust string cannot hold it) |
| an object that contains itself | carried; utils/ipc.ts's hash then throws V8's "Converting circular structure to JSON" with its path lines | refused with the bridge's own text | carried: the place where it is met again is `{"$ppo":"ref","v":<index of the object among the lists, objects, Maps and Sets it is inside of>}` (`JsValue::Other`); `ppo_common::js_payload::hashed` (and the copies in replays, dolphin_mods, dolphin_games, project_punch) throws V8's text with its lines, or the BigInt error if JSON.stringify meets a BigInt first; the bridge runs the same hash in the page after a Rust handler answered, so a handler that does not hash rejects too |
| a list that contains itself, from the page | contextBridge refuses it: "TypeError: Electron contextBridge recursion depth exceeded.  Nested objects deeper than 1000 are not supported." (it copies lists anew each time, objects once) | carried as a cycle | the same as Electron (the bridge's contextBridge copies lists as Electron's does) |
| an object reached twice, not a cycle | the same object twice (`===`) | two copies | two copies (a handler could tell only by `===`; none compares payload objects so) |
| RegExp, `new Boolean`, `new String`, `new Number`, `Object(1n)` | keeps what it is (own properties dropped, a RegExp's `lastIndex` 0) | a plain object (a String object's characters as keys) | tagged "regexp" (`source`, `flags`), "booleanObject", "stringObject", "numberObject", "bigintObject" (the primitive as `v`); `ppo_common::js_payload`'s `string_of`, `received`, `type_of`, `class_of`, `hashed` and `js_json`'s writers read them as JavaScript does (a BigInt object fails the hash) |
| a list's own non-index key made in the preload | kept | dropped | the same (not done) |

Not done for the new kinds: a property read through a "ref" (`payload.self.k`) gives undefined in
Rust (JavaScript: the named object's); the private `string_of` / `received` of replays,
dolphin_mods, dolphin_games, game_assets, settings, social and brawlback still name a RegExp or a
wrapper as a plain object (`[object Object]`, "an instance of Object"); ppo-settings'
updateSettings still checks the hash for a BigInt only, and a value with a cycle is stored where
the original's save fails on it (not run: needs its own golden case).

Checked by crates/common/tests/payload_clone.rs against golden/payload_clone.json (made by
golden/payload_clone.golden.js in the launcher's Electron, with the real bridge code; 67 values,
page and preload, each value as the handler has it and what the hash throws) and by
tools/parity/probes/payload_values.js in both launchers.

Readers that use `handle_wire`: replays, dolphin_mods, dolphin_games, project_punch, settings
(updateSettings), game_assets (getGameStageIcons), spectate and social (a null payload told apart
from no payload).
