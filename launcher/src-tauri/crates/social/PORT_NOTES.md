# ppo-social: port notes

`launcher/src/social` in Rust. Status and open points; kept current with the code.

## Ported

| TypeScript | Rust | Tests ported / total | Golden cases |
|---|---|---|---|
| `crypto.ts` | `src/crypto.rs` | 4 / 4 ("chat crypto" of crypto.test.ts) | `crypto.json`: 24 whole exchanges, 73 signatures at the edges, 111 identity keys, 35 session keys, 13 boxes, 9 plaintexts, 75 `fromHex`, 7 groups |
| `chat_text.ts` | `src/chat_text.rs` | 4 / 4 ("chat text" of crypto.test.ts) | `chat_text.json`: 1755 strings, 717 byte strings |
| `chat_history.ts` | `src/chat_history.rs` | 10 / 10 | `files.json`: 52 steps of writes with evictions (every file compared), 61 pages and 5 lists read from the TypeScript's files, 54 stored lines, 20 proofs |
| `shared_files.ts` | `src/shared_files.rs` | 2 / 2 ("shared chat files" of social_client.test.ts) | `files.json`: 5 lists written, 16 files read, 15 identity key files |
| `types.ts` | `src/types.rs` | - | - |

Golden files are in `tests/golden/`, each made by the `*.golden.ts` beside it (the command is at the top of the script);
`tests/golden.rs` reads them.

## Left

See the end of this file.

## Needs from others

- `ppo-common`: `common/badges.ts` (`isIconId`, `parseBadges`, `NameBadge`) and `common/profile.ts` (`characterName`,
  `countryName`) are ported privately in `src/common_port.rs` (`TODO(port)`), countries read from the TypeScript's own
  `src/common/countries.json`. To be replaced by `ppo_common::badges` / `ppo_common::profile`.
- `ppo-common::js`: `src/js.rs` has what this crate needed and `ppo_common::js` did not have: `JSON.stringify` of a
  value (numbers the JavaScript way, also indented), `Number(string)`, `String(value)`, `Date.parse`, a string cut at
  a UTF-16 length that says when it cut a character in half, `Number.isInteger` / `isSafeInteger` of a JSON value,
  `Date.now`, `Math.random`.

## Looks wrong in the original

- `crypto.ts` `verify`: the comment says "Strict (RFC 8032) like the server's `verify_strict`", but noble's
  `verify(..., { zip215: false })` checks `[8]sB = [8]R + [8]kA`, and ed25519-dalek's `verify_strict` checks
  `sB = R + kA` and refuses an R of small order. A sender can sign a DM with an R that has a part of small order: the
  launcher shows it, and the server refuses it in a report (`tests/golden/crypto.json`, "R plus the small point":
  18 signatures noble takes). Ported as noble does it (`crypto.rs` `verify`, from curve25519-dalek's group
  operations), so both launchers show the same lines.
- `chat_history.ts`: chunk number 99999999 + 1 is written as `100000000.jsonl`, which `CHUNK_RE` (eight digits) does
  not read back. Ported as it is.

## Differences that cannot be avoided

- A Rust string has no lone surrogates. `cleanText("a\ud800b")` (refused in TypeScript) cannot be asked; a string cut
  by `slice` inside a surrogate pair before the cleaner (`slice_whole`) is refused as the TypeScript refuses it.
- Log lines that print an error object (`log.warn("can't save a chat line", err)`) have Rust's text of the error after
  the same words, not Node's.
