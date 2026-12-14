/**
 * common/pplus_releases.ts, for src/pplus_releases.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/pplus_releases.golden.ts > src-tauri/crates/common/tests/golden/pplus_releases.json
 *
 * comparePPlusReleases ends in localeCompare, whose answer is the system's language's. The pairs of
 * `comparePPlusReleases` either differ in a number, or are made of ".", digits and lowercase English letters only
 * (every release name is), where that order is the characters' own; those of `localeCompare` have the same numbers
 * and other letters, and hold for the `locale` they were made in.
 */
import { comparePPlusReleases, isPPlusRelease, pplusReleaseLabel, replayPPlusRelease } from "@common/pplus_releases";

import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0x3210);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];

const NAMES: unknown[] = [
  "v3.2.0",
  "v3.2.1",
  "v3.2",
  "v3.2.1a",
  "v3.2.1rc1",
  "v3.2rc1",
  "v3.2.1abcdefghi",
  "v3.2.1abcdefghij",
  "v3.2.1a12345678",
  "v3.2.1a123456789",
  "v3.2.1A",
  "v3.2.1-rc1",
  "v3.2.1 ",
  " v3.2.1",
  "v3.2.1\n",
  "\nv3.2.1",
  "v3.2.1\nv3.2.2",
  "V3.2.1",
  "3.2.1",
  "v3",
  "v3.",
  "v3.2.",
  "v3..2",
  "v.3.2",
  "v3.2.1.0",
  "v3.2.1.a",
  "v3.2.1a.b",
  "v000.000.000",
  "v999.999.999",
  "v1000.0.0",
  "v0.1000.0",
  "v0.0.1000",
  "v0.0.0000",
  "v1.1.1z",
  "v1.1.1é",
  "v1.1.1aé",
  "v٣.٢.١",
  "v３.２.１",
  "v3․2․1",
  "v3.2.0; rm -rf",
  "3.2.0; rm -rf",
  "",
  "v",
  "latest",
  null,
  0,
  3.2,
  true,
  ["v3.2.1"],
  { release: "v3.2.1" },
];
const NAME_PIECES = ["v", "v", "3", "2", "1", "0", "12", "123", "1234", ".", ".", ".", "a", "rc", "z9", "B", " ", "-"];
while (NAMES.length < 220) {
  let name = "";
  const pieces = 1 + Math.floor(random() * 8);
  for (let i = 0; i < pieces; i++) {
    name += pick(NAME_PIECES);
  }
  NAMES.push(name);
}

const BUILD_VALUES: unknown[] = [
  "v3.2.1",
  "v3.2.0",
  "v4.0",
  "3.2.0; rm -rf",
  "v0.1.0",
  "v0.1.1",
  "v0.1.50",
  "v0.1.70",
  "v0.1.88",
  "v0.1.89",
  "v0.1.90",
  "v0.1.120",
  "v0.1.089",
  "v0.1.000089",
  "v0.1.000090",
  "v0.1.999999",
  "v0.1.0000089",
  "v0.1.1234567",
  "v0.1.",
  "v0.1.89\n",
  "v0.1.89 ",
  " v0.1.89",
  "v0.1.8a",
  "v0.1.-1",
  "v0.1.٨٩",
  "v0x1.89",
  "v0.2.89",
  "V0.1.89",
  "ec0a8220",
  "x",
  "",
  null,
  89,
  true,
  ["v0.1.89"],
];
const BUILDS: Array<{ pplus?: unknown; dolphin?: unknown }> = [{}];
for (const value of BUILD_VALUES) {
  BUILDS.push(
    { dolphin: value },
    { pplus: value },
    { pplus: value, dolphin: "v0.1.50" },
    { pplus: "x", dolphin: value },
  );
}

// Release names and near ones, of ".", digits and lowercase letters.
const SORTABLE = [
  "v3.2.0",
  "v3.2.1",
  "v3.2",
  "v3.2.00",
  "v3.02.0",
  "v03.2.0",
  "3.2.0",
  "v3.2.0a",
  "v3.2.0b",
  "v3.2.0rc1",
  "v3.2.0rc2",
  "v3.2.0rc10",
  "v3.2.1a",
  "v3.10.0",
  "v3.9.0",
  "v10.0",
  "v9.9.9",
  "v2.5",
  "v2.5b",
  "v2.50",
  "v3.2.0.0",
  "v3.2.0.1",
  "v1.0",
  "v1",
  "v",
  "",
  "v0.0.0",
  "v0",
  "0",
  "v..",
  ".",
  "vv3.2.0",
  "va.b.c",
  "a",
  "b",
  "v3.2a.1",
  "v3.2b.1",
  "v99999999999999999999.1",
  "v99999999999999999998.1",
  "v123456789012345678901234567890.1",
  "v1e3.0",
];
// Pieces parseInt reads its own way; used only against names whose numbers differ from theirs.
const ODD = [
  "v 4.1",
  "v+5.1",
  "v-6.1",
  "v6.-1",
  "v7. 2",
  "v0x10.1",
  "v8,5.1",
  "v1_000.1",
  "V9.1",
  "v12abc.3",
  "v13.3é",
];

const parts = (r: string): number[] =>
  r
    .replace(/^v/, "")
    .split(/[.]/)
    .map((x) => parseInt(x, 10) || 0);
function numbersDiffer(a: string, b: string): boolean {
  const pa = parts(a);
  const pb = parts(b);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    if ((pa[i] ?? 0) !== (pb[i] ?? 0)) {
      return true;
    }
  }
  return false;
}

const pairs: Array<{ a: string; b: string; out: number }> = [];
for (const a of SORTABLE) {
  for (const b of SORTABLE) {
    pairs.push({ a, b, out: comparePPlusReleases(a, b) });
  }
}
for (const a of ODD) {
  for (const b of [...SORTABLE, ...ODD]) {
    if (numbersDiffer(a, b)) {
      pairs.push({ a, b, out: comparePPlusReleases(a, b) }, { a: b, b: a, out: comparePPlusReleases(b, a) });
    }
  }
}

// Names whose numbers are the same and whose letters are not all lowercase English: the order is localeCompare's in
// the system's language (`locale`, which the Rust test checks it has before comparing these).
const SAME_NUMBERS = [
  "v3.2.1",
  "v3.2.1a",
  "v3.2.1A",
  "v3.2.1b",
  "v3.2.1B",
  "v3.2.1e",
  "v3.2.1é",
  "v3.2.1e\u0301",
  "v3.2.1f",
  "v3.2.1 a",
  "v3.2.1-a",
  "v3.2.1_a",
  "v3.2.1ä",
  "v3.2.1z",
  "v3.2.1Z",
  "v3.2.1ß",
  "v3.2.1ss",
  "v3.2.1ø",
  "v3.2.1o",
  "v3.2.1ǅ",
  "v3.2.1ω",
  "v3.2.1я",
  "v3.2.1中",
];
const localePairs: Array<{ a: string; b: string; out: number }> = [];
for (const a of SAME_NUMBERS) {
  for (const b of SAME_NUMBERS) {
    localePairs.push({ a, b, out: comparePPlusReleases(a, b) });
  }
}

const sorts: Array<{ names: string[]; out: string[] }> = [];
for (let i = 0; i < 24; i++) {
  const names = Array.from({ length: 2 + Math.floor(random() * 30) }, () => pick(SORTABLE));
  sorts.push({ names, out: [...names].sort(comparePPlusReleases) });
}

printGolden({
  isPPlusRelease: NAMES.map((s) => ({
    s,
    out: isPPlusRelease(s),
    ...(typeof s === "string" ? { label: pplusReleaseLabel(s) } : {}),
  })),
  replayPPlusRelease: BUILDS.map((build) => ({ build, out: replayPPlusRelease(build) })),
  comparePPlusReleases: pairs,
  locale: [{ locale: new Intl.Collator().resolvedOptions().locale }],
  localeCompare: localePairs,
  sort: sorts,
});
