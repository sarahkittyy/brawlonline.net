// What is held on the controllers, as the launcher's menus use it: the browser's Gamepad API has every controller but
// the GameCube adapter in Wii U mode, which the app reads (src-tauri/app/src/gamecube_adapter.rs).
import { GC_BUTTONS } from "@common/clip_hotkey";

export type PadDirection = "up" | "down" | "left" | "right";
export type PadAction = "confirm" | "back" | "menu" | "friends" | "settings" | "prevPage" | "nextPage";
export type PadKind = "standard" | "playstation" | "switch" | "gamecube";

export type Held = {
  dir: PadDirection | null;
  /** The right stick (the C-stick): it scrolls. */
  scroll: PadDirection | null;
  actions: ReadonlySet<PadAction>;
};

export const NOTHING_HELD: Held = { dir: null, scroll: null, actions: new Set() };
export const isHeld = (held: Held) => held.dir !== null || held.scroll !== null || held.actions.size > 0;

const DEADZONE = 0.5;
const SWITCH_DEADZONE = 0.38;

// Mayflash's adapter in PC mode (0079:1843/1844/1846) and others that a PC sees as a plain controller.
const GAMECUBE_ID =
  /gamecube|gc\s*adapter|smash\s*adapter|wup-028|mayflash|0079[:-]184[346]|vendor: 0079 product: 184[346]/i;
// Switch Pro Controller and Joy-Cons, over Bluetooth or USB.
const SWITCH_ID =
  /pro\s*controller|joy-?con|nintendo.*(gamepad|controller)|057e[:-]200[679]|vendor: 057e product: 200[679]/i;
const PLAYSTATION_ID = /dualsense|dualshock|playstation|054c/i;

export const padKind = (id: string): PadKind => {
  if (GAMECUBE_ID.test(id)) {
    return "gamecube";
  }
  if (SWITCH_ID.test(id)) {
    return "switch";
  }
  return PLAYSTATION_ID.test(id) ? "playstation" : "standard";
};

const stickDirection = (x = 0, y = 0, deadzone: number): PadDirection | null => {
  if (Math.max(Math.abs(x), Math.abs(y)) <= deadzone) {
    return null;
  }
  if (Math.abs(x) > Math.abs(y)) {
    return x < 0 ? "left" : "right";
  }
  return y < 0 ? "up" : "down";
};

/**
 * A hat switch on an axis (axes[9] on Mayflash's adapter and on a Switch Pro Controller over Bluetooth): -1 is up, and
 * clockwise by 2/7 a step to 1 (up-left); over 1.2 at rest. The diagonals are no direction.
 */
const hatDirection = (axis: number | undefined): PadDirection | null => {
  if (axis === undefined || Number.isNaN(axis) || Math.abs(axis) > 1.2) {
    return null;
  }
  const step = ((axis + 1) * 7) / 2;
  const near = Math.round(step);
  return Math.abs(step - near) > 0.35
    ? null
    : (["up", null, "right", null, "down", null, "left", null] as const)[near] ?? null;
};

/** Which button does what, by its number on the pad; the D-pad's four in the order of DPAD. */
type PadLayout = { dpad: readonly number[] } & Record<PadAction, readonly number[]>;
const DPAD = ["up", "down", "left", "right"] as const;

// The browser's standard layout: Xbox, PlayStation and everything that presents itself as one of them.
const STANDARD: PadLayout = {
  dpad: [12, 13, 14, 15],
  confirm: [0],
  back: [1],
  menu: [2],
  friends: [3],
  settings: [9],
  prevPage: [4, 6],
  nextPage: [5, 7],
};
const LAYOUTS: Record<PadKind, PadLayout> = {
  standard: STANDARD,
  playstation: STANDARD,
  // By the letters on it: A is the right button, B the bottom one, X the top one, Y the left one; + is Start.
  switch: { ...STANDARD, confirm: [1], back: [0], menu: [3], friends: [2] },
  // Mayflash's adapter in PC mode: X A B Y, L R, Z, Start; its D-pad goes round (up, right, down, left).
  gamecube: {
    dpad: [12, 14, 15, 13],
    confirm: [1],
    back: [2],
    menu: [0],
    friends: [3],
    settings: [9],
    prevPage: [4, 6],
    nextPage: [5, 7],
  },
};
const ACTIONS = Object.keys(STANDARD).filter((key): key is PadAction => key !== "dpad");

/** What is held on a controller of the browser's. */
export const readPad = (pad: Gamepad): Held => {
  const kind = padKind(pad.id);
  const standard = pad.mapping === "standard";
  // A GameCube controller that the browser gives the standard layout to has it.
  const layout = LAYOUTS[kind === "gamecube" && standard ? "standard" : kind];
  const pressed = (button: number) => pad.buttons[button]?.pressed === true;
  const deadzone = kind === "switch" ? SWITCH_DEADZONE : DEADZONE;
  const { axes } = pad;

  let dir = stickDirection(axes[0], axes[1], deadzone);
  dir ??= DPAD[layout.dpad.findIndex(pressed)] ?? null;
  if (!standard) {
    dir ??= hatDirection(axes[9]);
  }
  // The right stick, where it is known: other axes of a pad without the standard layout can be triggers, which rest at
  // -1.
  let scroll: PadDirection | null = null;
  if (standard || kind === "switch") {
    scroll = stickDirection(axes[2], axes[3], deadzone);
  } else if (kind === "gamecube") {
    scroll = stickDirection(axes[5], axes[2], deadzone);
  }
  return { dir, scroll, actions: new Set(ACTIONS.filter((action) => layout[action].some(pressed))) };
};

const gcBit = (name: string) => GC_BUTTONS.find((b) => b.name === name)?.bit ?? 0;
const GC_DPAD: readonly (readonly [number, PadDirection])[] = [
  [0x0008, "up"],
  [0x0004, "down"],
  [0x0001, "left"],
  [0x0002, "right"],
];
const GC_ACTIONS: readonly (readonly [number, PadAction])[] = [
  [gcBit("A"), "confirm"],
  [gcBit("B"), "back"],
  [gcBit("X"), "menu"],
  [gcBit("Y"), "friends"],
  [gcBit("Start"), "settings"],
  [gcBit("L"), "prevPage"],
  [gcBit("R"), "nextPage"],
  [gcBit("Z"), "nextPage"],
];
/** The C-stick's directions are the D-pad's bits, this far up. */
const C_STICK_SHIFT = 16;

/** What is held on the GameCube adapter's controllers (gamecube_adapter.rs `bits`; the stick counts as the D-pad). */
export const readAdapter = (buttons: number): Held => {
  const directionOf = (bits: number) => GC_DPAD.find(([bit]) => (bits & bit) !== 0)?.[1] ?? null;
  return {
    dir: directionOf(buttons),
    scroll: directionOf(buttons >>> C_STICK_SHIFT),
    actions: new Set(GC_ACTIONS.filter(([bit]) => (buttons & bit) !== 0).map(([, action]) => action)),
  };
};

/** The controllers the browser has. */
export const browserPads = (): Gamepad[] =>
  typeof navigator.getGamepads === "function"
    ? Array.from(navigator.getGamepads()).filter((pad): pad is Gamepad => pad != null && pad.connected)
    : [];

const applyRadialDeadzone = (rawX: number, rawY: number, dz: number): { x: number; y: number } => {
  const mag = Math.hypot(rawX, rawY);
  if (mag <= dz) {
    return { x: 0, y: 0 };
  }
  const scaled = Math.min(1, (mag - dz) / (1 - dz));
  const factor = scaled / mag;
  return { x: rawX * factor, y: rawY * factor };
};

const dirToVector = (dir: PadDirection | null): { x: number; y: number } | null => {
  if (dir === "left") {
    return { x: -0.85, y: 0 };
  }
  if (dir === "right") {
    return { x: 0.85, y: 0 };
  }
  if (dir === "up") {
    return { x: 0, y: 0.85 };
  }
  if (dir === "down") {
    return { x: 0, y: -0.85 };
  }
  return null;
};

/**
 * Reads continuous 2D left-stick input (x right, y up, range -1..1) with a smooth radial deadzone for analog controls
 * like the Theme Color wheel. Falls back to the D-pad (or hat switch) when pressed.
 */
export const readControllerStick = (state?: {
  buttons: number;
  stickX?: number;
  stickY?: number;
}): { x: number; y: number } => {
  if (state) {
    const analog = applyRadialDeadzone((state.stickX ?? 0) / 100, (state.stickY ?? 0) / 100, 0.14);
    if (analog.x !== 0 || analog.y !== 0) {
      return analog;
    }
    const dpadDir = GC_DPAD.find(([bit]) => (state.buttons & bit) !== 0)?.[1] ?? null;
    const dpadVec = dirToVector(dpadDir);
    if (dpadVec) {
      return dpadVec;
    }
  }

  for (const pad of browserPads()) {
    const analog = applyRadialDeadzone(pad.axes[0] ?? 0, -(pad.axes[1] ?? 0), 0.16);
    if (analog.x !== 0 || analog.y !== 0) {
      return analog;
    }
    const kind = padKind(pad.id);
    const standard = pad.mapping === "standard";
    const layout = LAYOUTS[kind === "gamecube" && standard ? "standard" : kind];
    const pressed = (button: number) => pad.buttons[button]?.pressed === true;
    const dpadDir = DPAD[layout.dpad.findIndex(pressed)] ?? (!standard ? hatDirection(pad.axes[9]) : null);
    const dpadVec = dirToVector(dpadDir);
    if (dpadVec) {
      return dpadVec;
    }
  }

  return { x: 0, y: 0 };
};

const REPEAT = { first: 320, next: 120 };
/** The longest time one scroll is for: a page that was busy goes on from where it was, it does not leap. */
const MAX_SCROLL_MS = 50;
const FIRST_SCROLL_MS = 16;

/**
 * Turns what is held into presses: each button once, a held direction again and again, and the right stick as the time
 * it was held since the last look. What is already held at the start (or after `ignoreHeld`) counts only once it was let
 * go: the button that closed a game does nothing here.
 */
export class PadPresses {
  private before = NOTHING_HELD;
  private repeatAt = 0;
  private waitForRelease = true;

  private lookedAt = 0;

  constructor(
    private readonly press: {
      move: (dir: PadDirection) => void;
      scroll: (dir: PadDirection, ms: number) => void;
      act: (action: PadAction) => void;
    },
  ) {}

  ignoreHeld() {
    this.waitForRelease = true;
    this.before = NOTHING_HELD;
  }

  update(held: Held, now: number) {
    // (Nothing held: it may not have been looked at for long.)
    const since = this.before.scroll === null ? FIRST_SCROLL_MS : Math.min(MAX_SCROLL_MS, now - this.lookedAt);
    this.lookedAt = now;
    if (this.waitForRelease) {
      this.waitForRelease = isHeld(held);
      return;
    }
    const { before } = this;
    this.before = held;
    if (held.dir !== null) {
      if (held.dir !== before.dir) {
        this.repeatAt = now + REPEAT.first;
        this.press.move(held.dir);
      } else if (now >= this.repeatAt) {
        this.repeatAt = now + REPEAT.next;
        this.press.move(held.dir);
      }
    }
    if (held.scroll !== null) {
      this.press.scroll(held.scroll, since);
    }
    for (const action of held.actions) {
      if (!before.actions.has(action)) {
        this.press.act(action);
      }
    }
  }
}
