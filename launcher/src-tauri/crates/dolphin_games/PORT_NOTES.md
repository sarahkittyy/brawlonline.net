# ppo-dolphin-games: port notes

The port of `launcher/src/dolphin/games/` (built-in games: the catalog, packs, card lists, installs,
endpoints). One Rust module per TypeScript file, with its name. Kept current with every commit.

## Order

1. `types`, `catalog`, `pack`, `card_files` (+ `card_files_testing`) with their tests.
2. `games` (the `Games` store) with games.test.ts's install cases.
3. `ipc`, `setup` and the endpoints' golden file.

Files that are not the TypeScript's: `error.rs` (GamesError, GamesCancelled, PackError and what
comes from below, with `String(err)`), `abort.rs` (AbortController with its reason), `file.rs`
(fs/promises file handles on blocking threads).

`api.ts` is the page's half: not ported. `games.store.e2e.test.ts` needs a published store and
downloads gigabytes; it is skipped in the normal run (no env) and not ported.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
| --- | --- | --- | --- |
| `types.ts` | `src/types.rs` | (no tests) | - |
| `catalog.ts` | `src/catalog.rs` | 11 / 11 ("the catalog" of games.test.ts) | none yet |
| `pack.ts` | `src/pack.rs` | 4 / 4 (pack.test.ts) + 7 / 7 ("a card from a pack" of games.test.ts) | none yet |
| `card_files.ts` | `src/card_files.rs` | 8 / 8, each on FAT16 and FAT32 (16 runs) | none yet |
| `card_files_testing.ts` | `src/card_files_testing.rs` | (helper) | - |

## What is left

`games.ts`, `ipc.ts`, `setup.ts`; golden files.

## Needs from others

- `CardCodeset` (mods/types.ts) is defined here (`types::CardCodeset`, same two fields): the mods
  manager imports this crate's `InstalledGame`, so this crate cannot depend on ppo-dolphin-mods.

## How other crates use this

- `types::InstalledGame` (the mods manager's `setCatalogGames`), `KeptRelease`, `CatalogGame`.
- Byte counts are `u64`; progress numbers are `f64` (JavaScript's arithmetic, kept for >2^53 sums).
- `pack::RangeFetch` is `Arc<dyn Fn(url, first, last, Option<Signal>) -> BoxFuture<GamesResult<Vec<u8>>>>`.

## Looks wrong in the original

- `parseCatalog` orders games by the raw `id` of `games`' entries but keys them by the trimmed id:
  an entry whose id has spaces around it goes after the others. Ported as it is.

## Deviations

- `card_files_testing` deflates with flate2, so its lists and packs are not Node's bytes (test
  helper only; what they hold is the same).
