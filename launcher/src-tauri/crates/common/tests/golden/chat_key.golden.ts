/**
 * common/chat_key.ts, for src/chat_key.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/chat_key.golden.ts > src-tauri/crates/common/tests/golden/chat_key.json
 */
import type { ChatKeyPress } from "@common/chat_key";
import { chatKeyExpression, chatKeyLabel, DEFAULT_CHAT_KEY } from "@common/chat_key";

import { printGolden } from "./_lines";

const codes: [string, string][] = [
  ["Enter", "Enter"],
  ["Tab", "Tab"],
  ["Space", " "],
  ["Backquote", "`"],
  ["Minus", "-"],
  ["Equal", "="],
  ["BracketLeft", "["],
  ["BracketRight", "]"],
  ["Backslash", "\\"],
  ["Semicolon", ";"],
  ["Quote", "'"],
  ["Comma", ","],
  ["Period", "."],
  ["Slash", "/"],
  ["Escape", "Escape"],
  ["ShiftLeft", "Shift"],
  ["ControlRight", "Control"],
  ["ArrowUp", "ArrowUp"],
  ["Numpad1", "1"],
  ["NumpadEnter", "Enter"],
  ["IntlBackslash", "<"],
  ["F13", "F13"],
  ["F0", "F0"],
  ["", ""],
  ["KeyAA", "a"],
  ["keya", "a"],
  ["Keya", "a"],
  ["Key1", "1"],
  ["DigitA", "a"],
  ["Digit10", "1"],
  ["KeyÄ", "ä"],
  [" KeyA", "a"],
  ["KeyA ", "a"],
];
for (let n = 1; n <= 12; n++) {
  codes.push([`F${n}`, `F${n}`]);
}
for (const letter of "ABCDEFGHIJKLMNOPQRSTUVWXYZ") {
  codes.push([`Key${letter}`, letter.toLowerCase()]);
}
for (const digit of "0123456789") {
  codes.push([`Digit${digit}`, digit]);
}

// What another layout, a dead key or Caps Lock can put in `key` for the same position.
const otherKeys = [
  "z",
  "Q",
  "&",
  "ö",
  "é",
  "😀",
  "",
  "Dead",
  " ",
  "~",
  "\u007f",
  "\u001f",
  "_",
  "{",
  "|",
  "@",
  "0",
  "ß",
  "я",
];

const platforms = ["win32", "darwin", "linux", "freebsd"];

const expressionCases: { event: ChatKeyPress; platform: string; out: string | null }[] = [];
for (const [code, key] of codes) {
  for (const platform of platforms) {
    for (const k of [key, ...otherKeys]) {
      const event = { code, key: k };
      expressionCases.push({ event, platform, out: chatKeyExpression(event, platform) });
    }
  }
}
const modifiers: Partial<ChatKeyPress>[] = [
  { ctrlKey: true },
  { altKey: true },
  { shiftKey: true },
  { metaKey: true },
  { ctrlKey: false, altKey: false, shiftKey: false, metaKey: false },
  { ctrlKey: false, shiftKey: true },
];
for (const extra of modifiers) {
  for (const platform of platforms) {
    for (const [code, key] of [
      ["KeyT", "t"],
      ["Slash", "/"],
      ["Digit1", "!"],
      ["Escape", "Escape"],
    ]) {
      const event = { code, key, ...extra };
      expressionCases.push({ event, platform, out: chatKeyExpression(event, platform) });
    }
  }
}

const expressions = new Set<string>([DEFAULT_CHAT_KEY]);
for (const c of expressionCases) {
  if (c.out !== null) {
    expressions.add(c.out);
    // Without its backticks, and as Dolphin writes a key of a named device.
    expressions.add(c.out.slice(1, -1));
    expressions.add(`\`DInput/0/Keyboard Mouse:${c.out.slice(1, -1)}\``);
  }
}
for (const other of [
  "",
  "  ",
  " `T` ",
  "\t`RETURN`\n",
  "T",
  "t",
  "`t`",
  "@(`Ctrl`+`T`)",
  "`Ctrl` & `T`",
  "``",
  "`",
  "` `",
  "`a`b`",
  "`XInput2/0/Virtual core pointer:Click 1`",
  "`a:b:c`",
  "`:`",
  "`colon`",
  "a:b",
  "under_score",
  "_",
  "`asciitilde`",
  "`bar`",
  "`grave`",
  "`Tilde`",
  "`GRAVE`",
  "`F12`",
  "F12",
  "`F13`",
  "`Shift`",
  "`é`",
  "é",
  "`😀`",
  "`line\nbreak`",
  "\ufeff`T`\ufeff",
  "`space`",
  "`Space`",
  "`SPACE`",
  "` `",
  "`minus`",
  "`-`",
  "-",
  "`undefined`",
  "`constructor`",
]) {
  expressions.add(other);
}

printGolden({
  chatKeyExpression: expressionCases,
  chatKeyLabel: [...expressions].map((expression) => ({ expression, out: chatKeyLabel(expression) })),
});
