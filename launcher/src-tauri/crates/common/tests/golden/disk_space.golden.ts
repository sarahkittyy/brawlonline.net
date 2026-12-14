/**
 * common/disk_space.ts, for src/disk_space.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/disk_space.golden.ts > src-tauri/crates/common/tests/golden/disk_space.json
 *
 * NaN and the infinities are written as their names (JSON has no such numbers).
 */
import {
  DISK_SPACE_MESSAGE_PREFIX,
  diskSpaceMessage,
  formatBytes,
  isDiskSpaceError,
  withoutIpcPrefix,
} from "@common/disk_space";

import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0xd15c);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];

const written = (n: number | null): number | string | null => (n == null || Number.isFinite(n) ? n : String(n));

const SIZES: number[] = [
  0,
  -0,
  0.5,
  1,
  999,
  1000,
  1001,
  1024,
  999_000,
  999_001,
  999_999,
  999_999.5,
  1e6,
  1_000_001,
  1_400_000,
  1_499_999,
  1_500_000,
  1_500_001,
  2_500_000,
  12e6,
  999_499_999,
  999_500_000,
  999_999_999,
  1e9,
  1_000_000_001,
  1_049_999_999,
  1_050_000_000,
  1_050_000_001,
  1.25e9,
  1.35e9,
  1.45e9,
  1.55e9,
  2_114_556_060,
  4.2e9,
  9.95e9,
  9.949e9,
  99.95e9,
  1e12,
  1.5e15,
  2 ** 53,
  1e20,
  1e21,
  1.5e21,
  1e30,
  1.7e308,
  -1,
  -999,
  -1000,
  -1001,
  -1e6,
  -5e9,
  NaN,
  Infinity,
  -Infinity,
];
while (SIZES.length < 300) {
  const magnitude = 10 ** (random() * 13);
  SIZES.push(random() < 0.7 ? Math.floor(magnitude) : magnitude);
}

const WHATS = ["Dolphin", "Dolphin's set-up", "the game", "Project+ v3.2.1", "", "the ISO “Brawl”"];
const PLACES = ["C:", "D:", "the disk of /home/ana/.config/Brawl Online", "the disk of /Volumes/Jeux é", ""];
const MESSAGES: Array<{ what: string; place: string; needBytes: number | null; freeBytes: number | null }> = [
  { what: "Dolphin", place: "C:", needBytes: 4.2e9, freeBytes: 1.25e9 },
  { what: "Dolphin's set-up", place: "C:", needBytes: null, freeBytes: 12e6 },
  { what: "the game", place: "D:", needBytes: null, freeBytes: null },
  { what: "the game", place: "D:", needBytes: 0, freeBytes: 0 },
  { what: "the game", place: "D:", needBytes: 5e9, freeBytes: null },
  { what: "the game", place: "D:", needBytes: NaN, freeBytes: Infinity },
];
while (MESSAGES.length < 80) {
  MESSAGES.push({
    what: pick(WHATS),
    place: pick(PLACES),
    needBytes: random() < 0.3 ? null : pick(SIZES),
    freeBytes: random() < 0.3 ? null : pick(SIZES),
  });
}

const full = diskSpaceMessage({ what: "Dolphin", place: "C:", needBytes: 1e9, freeBytes: 5e6 });
const TEXTS: string[] = [
  "",
  full,
  `Error invoking remote method 'downloadDolphin': DiskSpaceError: ${full}`,
  `Error invoking remote method 'downloadDolphin': Error: ${full}`,
  `Error invoking remote method 'downloadDolphin': ${full}`,
  "Error invoking remote method 'downloadDolphin': DiskSpaceError: Not enough disk space on C: for Dolphin: 1 GB needed",
  "Error invoking remote method 'downloadDolphin': Error: EPERM",
  "Error invoking remote method 'downloadDolphin': Error: ENOSPC: no space left on device, write",
  "Error invoking remote method 'x': Error: No netplay Dolphin found",
  "Dolphin is already open",
  "not enough disk space",
  "Not enough disk  space",
  "Not enough disk space",
  "It said: Not enough disk space on C:",
  "Error invoking remote method '': Error: empty name",
  "Error invoking remote method 'a b-c:d': TypeError: x is not a function",
  "Error invoking remote method 'x': Error: Error: twice",
  "Error invoking remote method 'x': ErrorError: joined",
  "Error invoking remote method 'x': My_Error2Error: with digits",
  "Error invoking remote method 'x': Error:no space after",
  "Error invoking remote method 'x': Error : space before",
  "Error invoking remote method 'x': error: lowercase",
  "Error invoking remote method 'x': Errors: plural",
  "Error invoking remote method 'x': AnError and then Error: later",
  "Error invoking remote method 'x': Disk-SpaceError: a hyphen",
  "Error invoking remote method 'x': ÉError: not a word character",
  "Error invoking remote method 'x': Error: ",
  "Error invoking remote method 'x': ",
  "Error invoking remote method 'x':",
  "Error invoking remote method 'x'",
  "Error invoking remote method 'x",
  "Error invoking remote method x: Error: no quotes",
  "Error invoking remote method 'it's': Error: a quote in the name",
  "Error invoking remote method 'it': 's': Error: two",
  "Error invoking remote method 'two\nlines': Error: in the name",
  "Error invoking remote method 'x': Error: two\nlines",
  " Error invoking remote method 'x': Error: a space first",
  "error invoking remote method 'x': Error: lowercase start",
  "Error: Error invoking remote method 'x': Error: not at the start",
  "Error invoking remote method 'x': Error: Error invoking remote method 'y': Error: nested",
  "Error invoking remote method 'é😀': RangeError: non-ASCII name",
  "Error invoking remote method 'x': RangeError: é😀 non-ASCII text",
];
const STARTS = ["Error invoking remote method '", "Error invoking remote method ", "", "Error: "];
const NAMES = ["x", "downloadDolphin", "", "a'b", "é"];
const JOINS = ["': ", "' : ", "':", "'", ": "];
const KINDS = ["Error: ", "DiskSpaceError: ", "TypeError: ", "Error:", "_Error: ", "9Error: ", "Err: ", "", " Error: "];
const ENDS = ["done", full, "", "Error: again", "Not enough disk space"];
while (TEXTS.length < 140) {
  TEXTS.push(`${pick(STARTS)}${pick(NAMES)}${pick(JOINS)}${pick(KINDS)}${pick(ENDS)}`);
}

printGolden({
  constants: [{ DISK_SPACE_MESSAGE_PREFIX }],
  formatBytes: SIZES.map((n) => ({ n: written(n), out: formatBytes(n) })),
  diskSpaceMessage: MESSAGES.map((m) => ({
    ...m,
    needBytes: written(m.needBytes),
    freeBytes: written(m.freeBytes),
    out: diskSpaceMessage(m),
  })),
  messages: TEXTS.map((message) => ({
    message,
    isDiskSpaceError: isDiskSpaceError(message),
    withoutIpcPrefix: withoutIpcPrefix(message),
  })),
});
