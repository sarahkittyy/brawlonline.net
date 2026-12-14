# ppo-dolphin: port notes

Work package 19 ("dolphin core"): `launcher/src/dolphin/manager.ts`, `instance.ts`, `setup.ts`,
`ipc.ts` and their tests. Done by three agents in turn (part A: the crate, `instance.ts`, the
manager's state and its first areas; part B: launching; part C: snapshot makers, the card migration,
setup/ipc and the traits other crates wait for). Kept current with every commit.

## Status

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `instance.ts` | `src/instance.rs` | 2 / 2 (`instance.test.ts`; 4 of the port's own, 1 unit) | none yet |

The stand-in program for Dolphin is the crate's bin `ppo-dolphin-stand-in` (`stand_in/main.rs`):
tests and golden scripts start it, never the real Dolphin.
