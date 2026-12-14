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
| an object that contains itself | carried | refused with the bridge's own text | the same (not done) |
| RegExp, `new Boolean`, `new String` | keeps its prototype | a plain object | the same (not done) |
| a list's own non-index key made in the preload | kept | dropped | the same (not done) |

Checked by crates/common/tests/payload_clone.rs against golden/payload_clone.json (made by
golden/payload_clone.golden.js in the launcher's Electron, with the real bridge code; 58 values,
page and preload) and by tools/parity/probes/payload_values.js in both launchers.

Readers that use `handle_wire`: replays, dolphin_mods, dolphin_games, project_punch, settings
(updateSettings), game_assets (getGameStageIcons), spectate and social (a null payload told apart
from no payload).
