/**
 * How a golden file is made: the TypeScript the launcher runs today computes the answers, a Rust
 * test reads them and must give the same (src-tauri/PORTING.md, "Golden files").
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/tools/golden/example.ts > src-tauri/crates/<crate>/tests/golden/<name>.json
 */
import { parseBrawlLink } from "@common/brawl_link";

const inputs = [
  "brawlonline://room/create?ruleset=KFQBTR",
  "brawlonline://room/join?code=abcd",
  "brawlonline://play",
  "https://example.invalid",
  "",
];

// eslint-disable-next-line no-console
console.log(
  JSON.stringify(
    inputs.map((input) => ({ input, output: parseBrawlLink(input) ?? null })),
    null,
    1,
  ),
);
