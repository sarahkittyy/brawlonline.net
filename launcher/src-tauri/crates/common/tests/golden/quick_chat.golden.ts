/**
 * common/quick_chat.ts, for src/quick_chat.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/quick_chat.golden.ts > src-tauri/crates/common/tests/golden/quick_chat.json
 *
 * No text here has half a surrogate pair: a Rust string cannot hold one.
 */
import {
  DEFAULT_QUICK_CHAT,
  EMPTY_QUICK_CHAT,
  limitQuickChatMessage,
  normalizeQuickChat,
  QUICK_CHAT_FILE,
  quickChatFileText,
  quickChatLength,
} from "@common/quick_chat";

import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0x9c4a7);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];
const cp = (...codePoints: number[]): string => String.fromCodePoint(...codePoints);

// Every edge of the dropped ranges, the white space JavaScript knows, and characters of 1 to 4 bytes.
const EDGES = [
  0x00, 0x07, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x1f, 0x20, 0x7e, 0x7f, 0x80, 0x85, 0x9f, 0xa0, 0xa1, 0x7ff, 0x800, 0x1680,
  0x2000, 0x200a, 0x200b, 0x200f, 0x2010, 0x2028, 0x2029, 0x202a, 0x202e, 0x202f, 0x205f, 0x2060, 0x2064, 0x2065,
  0x2066, 0x206f, 0x2070, 0x3000, 0xfefe, 0xfeff, 0xff00, 0xffff, 0x10000, 0x1f600, 0x10ffff,
];
const WORDS = [
  "gg",
  "wp",
  "one more",
  "ね",
  "é",
  "ß",
  "😀",
  "👍🏽",
  "é",
  "ﬁ",
  "漢字",
  "Ω",
  " ",
  "  ",
  "!",
  "'",
  '"',
  "\\",
];

function randomText(maxPieces: number): string {
  let text = "";
  const pieces = Math.floor(random() * maxPieces);
  for (let i = 0; i < pieces; i++) {
    text += random() < 0.3 ? cp(pick(EDGES)) : pick(WORDS);
  }
  return text;
}

const texts: string[] = [
  "",
  "gg",
  "one\nmore ",
  "a\r\nb\tc",
  `gg${cp(0x202e)} wp${cp(0x200b)}${cp(0x07)}`,
  "a".repeat(99),
  "a".repeat(100),
  "a".repeat(101),
  "a".repeat(150),
  "ね".repeat(99),
  "ね".repeat(100),
  "ね".repeat(101),
  "ね".repeat(120),
  "😀".repeat(74),
  "😀".repeat(75),
  "😀".repeat(76),
  "😀".repeat(120),
  // 299 bytes, then a character that does not fit, then one that would.
  `${"ね".repeat(99)}aa😀b`,
  `${"ね".repeat(99)}aéb`,
  `${"é".repeat(100)}x`,
  `${cp(0x200b).repeat(200)}${"a".repeat(100)}b`,
  `${"\n".repeat(100)}b`,
  ...EDGES.map((edge) => `a${cp(edge)}b`),
  ...EDGES.map((edge) => cp(edge).repeat(101)),
];
while (texts.length < 420) {
  texts.push(randomText(random() < 0.2 ? 160 : 30));
}

const SETTINGS: unknown[] = [
  null,
  0,
  1,
  "gg",
  true,
  {},
  { 0: "gg", length: 1 },
  [],
  ["gg"],
  ["gg", 3, null],
  [null, "wp"],
  [["gg"], { text: "gg" }, true, 0, "ok"],
  [...DEFAULT_QUICK_CHAT],
  [...EMPTY_QUICK_CHAT],
  [...DEFAULT_QUICK_CHAT, "a 17th", "an 18th"],
  Array<string>(16).fill("a".repeat(150)),
  Array<string>(40).fill("😀".repeat(120)),
];
while (SETTINGS.length < 60) {
  const length = Math.floor(random() * 20);
  SETTINGS.push(
    Array.from({ length }, () => (random() < 0.2 ? pick<unknown>([null, 5, false, {}, []]) : randomText(40))),
  );
}

const FILES: string[][] = [
  [],
  ["  gg   wp  "],
  [...DEFAULT_QUICK_CHAT],
  [...EMPTY_QUICK_CHAT],
  [`a${cp(0xa0)}${cp(0x3000)}b`, ` ${cp(0x2028)} `, `x${cp(0x85)}y`, "\ttab\t", `q${cp(0x2029)}${cp(0x1680)}r`],
  ['say "hi"', "back\\slash", "</script>", "é😀"],
  [...DEFAULT_QUICK_CHAT, "a 17th"],
];
while (FILES.length < 80) {
  const length = Math.floor(random() * 18);
  FILES.push(Array.from({ length }, () => randomText(25)));
}

printGolden({
  constants: [{ DEFAULT_QUICK_CHAT, EMPTY_QUICK_CHAT, QUICK_CHAT_FILE }],
  limitQuickChatMessage: texts.map((text) => ({
    text,
    out: limitQuickChatMessage(text),
    length: quickChatLength(text),
  })),
  normalizeQuickChat: SETTINGS.map((messages) => ({
    messages,
    out: normalizeQuickChat(messages as unknown[]),
  })),
  quickChatFileText: FILES.map((messages) => ({ messages, out: quickChatFileText(messages) })),
});
