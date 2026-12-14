/**
 * common/input_display.ts, input_delay.ts and clip_hotkey.ts (settings' value rules), for
 * src/input_display.rs, src/input_delay.rs and src/clip_hotkey.rs. One script, three files:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/settings_values.golden.ts input_display > src-tauri/crates/common/tests/golden/input_display.json
 *   (the same with input_delay and clip_hotkey)
 */
import {
  clipButtonsAt,
  currentClipButtons,
  DEFAULT_CLIP_BUTTONS,
  GC_BUTTON_MASK,
  GC_BUTTONS,
  hotkeyButtons,
  hotkeyLabel,
  withClipHotkey,
} from "@common/clip_hotkey";
import {
  inputDelayForGame,
  inputDelayFrames,
  inputDelayFromFrames,
  isInputDelayProfile,
  normalizeInputDelay,
  offlineDelayFrames,
  onlineFramesToMatch,
  profileUsualFrames,
  splitMatchOffline,
} from "@common/input_delay";
import {
  DEFAULT_INPUT_DISPLAY,
  INPUT_DISPLAY_MAX_WIDTH,
  INPUT_DISPLAY_MIN_WIDTH,
  INPUT_DISPLAY_REQUEST_FILE,
  normalizeInputDisplay,
} from "@common/input_display";

import { printGolden, seededRandom } from "./_lines";

const random = seededRandom(0x5e77);
const pick = <T>(items: readonly T[]): T => items[Math.floor(random() * items.length)];

function inputDisplay() {
  const junk: unknown[] = [
    null,
    "3",
    "",
    true,
    false,
    [],
    {},
    [1],
    { x: 1 },
    0,
    1,
    -1,
    0.5,
    -0.5,
    1e300,
    -1e300,
    2.5,
    3.5,
    -2.5,
  ];
  const numbers = () =>
    pick([
      () => Math.round(random() * 1200 - 100),
      () => random() * 1200 - 100,
      () => Math.round(random() * 2000) / 2,
      () => pick([0, 1, 59, 60, 61, 599, 600, 601, 999, 1000, 1001, -0.4, 59.5, 600.5, 219.5, 220.5]),
    ])();
  const field = () => (random() < 0.8 ? numbers() : pick(junk));
  const stored: unknown[] = [
    null,
    {},
    [],
    "text",
    5,
    true,
    { x: null, y: "3", enabled: 1 },
    { width: 5 },
    { width: 5000 },
    { x: 900, y: 900, width: 300 },
    { x: -40, y: -1, width: 200.4 },
    { enabled: true, x: 10, y: 20, width: 250 },
    { enabled: "true" },
    { enabled: null, extra: 1 },
    [{ x: 1 }],
  ];
  for (let i = 0; i < 700; i++) {
    const s: Record<string, unknown> = {};
    if (random() < 0.9) {
      s.x = field();
    }
    if (random() < 0.9) {
      s.y = field();
    }
    if (random() < 0.9) {
      s.width = field();
    }
    if (random() < 0.7) {
      s.enabled = random() < 0.8 ? random() < 0.5 : pick(junk);
    }
    stored.push(s);
  }
  const cases: unknown[] = stored.map((s) => ({ s, out: normalizeInputDisplay(s as never) }));
  for (const pictureAspect of [4 / 3, 16 / 9, 16 / 10, 21 / 9, 1, 0.5, 5, 10]) {
    for (let i = 0; i < 40; i++) {
      const s = { x: numbers(), y: numbers(), width: numbers(), enabled: random() < 0.5 };
      cases.push({ s, pictureAspect, out: normalizeInputDisplay(s, pictureAspect) });
    }
  }
  printGolden({
    constants: [
      { DEFAULT_INPUT_DISPLAY, INPUT_DISPLAY_MIN_WIDTH, INPUT_DISPLAY_MAX_WIDTH, INPUT_DISPLAY_REQUEST_FILE },
    ],
    normalizeInputDisplay: cases,
  });
}

function inputDelay() {
  const values: unknown[] = [
    ...[-6, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 100, 2.5, -0.5, 0.5, 1e21, -3.5, 8.000001],
    ...[
      "-5",
      "-4",
      "-3",
      "-2",
      "-1",
      "0",
      "1",
      "2",
      "3",
      "4",
      "5",
      "6",
      "7",
      "8",
      "9",
      "",
      " ",
      "auto",
      "1.5",
      "1.0",
      " 2 ",
      "\t3\n",
    ],
    ...[
      "+4",
      "0x2",
      "0b11",
      "1e0",
      "2e0",
      ".5",
      "8.",
      "-0",
      "-3.0",
      "Infinity",
      "-Infinity",
      "NaN",
      "1 2",
      "2,0",
      "٣",
      "１",
      "\ufeff2",
    ],
    ...[null, true, false, [], [2], {}, { valueOf: 2 }, "true", "null", ["2"], [[1]]],
  ];
  const numbers = [
    -6, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 100, 2.5, -0.5, 0.5, -3.5, 1e21, 8.000001, -4.5, 1e-9,
  ];
  const offline: unknown[] = [];
  for (const inputDelay of numbers) {
    for (const lastOnline of [null, -1, 0, 1, 2, 3, 5, 9, 10, 12, 2.5, 1e9]) {
      for (const interpolates of [false, true]) {
        offline.push({
          inputDelay,
          lastOnline,
          interpolates,
          onlineFramesToMatch: onlineFramesToMatch(inputDelay, lastOnline, interpolates),
          offlineOn: offlineDelayFrames(inputDelay, true, lastOnline, interpolates),
          offlineOff: offlineDelayFrames(inputDelay, false, lastOnline, interpolates),
        });
      }
    }
  }
  printGolden({
    normalizeInputDelay: values.map((value) => ({
      value,
      out: normalizeInputDelay(value),
      split: splitMatchOffline(value),
    })),
    numbers: numbers.map((n) => ({
      n,
      isInputDelayProfile: isInputDelayProfile(n),
      forGame: inputDelayForGame(n, false),
      forGameInterpolating: inputDelayForGame(n, true),
      inputDelayFrames: inputDelayFrames(n),
      inputDelayFromFrames: inputDelayFromFrames(n),
      profileUsualFrames: profileUsualFrames(n),
    })),
    offline,
  });
}

function clipHotkey() {
  const masks: number[] = [0, DEFAULT_CLIP_BUTTONS, GC_BUTTON_MASK, 0xffff, 0x2000, 0x0080, 0x1f7f, 0x8000];
  for (const b of GC_BUTTONS) {
    masks.push(b.bit);
  }
  for (let i = 0; i < 320; i++) {
    masks.push(Math.floor(random() * 0x10000));
  }
  const badEntries: unknown[] = [
    null,
    5,
    "x",
    [],
    {},
    { buttons: 0, since: 10 },
    { buttons: 0x2000, since: 10 },
    { buttons: 1.5, since: 10 },
    { buttons: "112", since: 10 },
    { buttons: 0x70, since: null },
    { buttons: 0x70, since: "10" },
    { buttons: 0x70 },
    { since: 10 },
    [0x70, 10],
    true,
  ];
  const oddEntries: unknown[] = [
    { buttons: 0x2070, since: 1500 },
    { buttons: 2 ** 40 + 0x100, since: 2500 },
    { buttons: -1, since: 3500 },
    { buttons: 0x160, since: 1000.5, note: "kept as it is" },
    { buttons: 0x1004, since: -5 },
    { buttons: 0x400, since: 1e15 },
  ];
  const histories: unknown[][] = [[], [null], badEntries, oddEntries];
  for (let i = 0; i < 220; i++) {
    const history: unknown[] = [];
    const length = Math.floor(random() * 6);
    for (let j = 0; j < length; j++) {
      const kind = random();
      if (kind < 0.7) {
        history.push({
          buttons: pick(masks),
          since: pick([0, 1000, 2000, 2000, 3000, 4000, Math.floor(random() * 5000)]),
        });
      } else if (kind < 0.85) {
        history.push(pick(oddEntries));
      } else {
        history.push(pick(badEntries));
      }
    }
    histories.push(history);
  }
  printGolden({
    constants: [{ GC_BUTTON_MASK, DEFAULT_CLIP_BUTTONS, GC_BUTTONS }],
    hotkeyLabel: masks.map((buttons) => ({
      buttons,
      label: hotkeyLabel(buttons),
      hotkeyButtons: hotkeyButtons(buttons),
    })),
    histories: histories.map((history) => ({
      history,
      current: currentClipButtons(history as never),
      at: [-10, 0, 500, 1000, 1000.5, 1999, 2000, 2500, 3000, 4999, 1e16].map((time) => ({
        time,
        buttons: clipButtonsAt(history as never, time),
      })),
      with: [0, DEFAULT_CLIP_BUTTONS, 0x160, 0x2160, 0x2000, pick(masks)].map((buttons) => ({
        buttons,
        now: 6000,
        out: withClipHotkey(history as never, buttons, 6000),
      })),
    })),
  });
}

const which = process.argv[2];
if (which === "input_display") {
  inputDisplay();
} else if (which === "input_delay") {
  inputDelay();
} else if (which === "clip_hotkey") {
  clipHotkey();
} else {
  throw new Error("Which file: input_display, input_delay or clip_hotkey");
}
