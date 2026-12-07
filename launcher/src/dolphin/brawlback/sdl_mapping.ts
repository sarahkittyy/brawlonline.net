// A controller mapped through SDL in our Dolphin, carried to a Brawlback Dolphin that has no SDL.
//
// Brawlback's Dolphin v1.0.0 to v1.0.2 is built without Dolphin's SDL backend (Brawlback-Dolphin
// defines HAVE_SDL3 only since e4f25d9, 2026-12-04, "Enable SDL controller backend"; the v1.0.2
// zips carry a Dolphin of 2026-12-02). A port 1 of `SDL/0/Xbox Series X Controller` names a device
// it never finds, and the player's controller does nothing in the match (bug reports #484, #502:
// Linux, its log lists the same pad only as `evdev/0/Microsoft Xbox Series S|X Controller`).
//
// So the carried mapping is moved to a backend that Dolphin has, control by control:
// - Linux: evdev. The pad's codes are read from sysfs (what Dolphin's evdev backend reads through
//   libevdev), and each SDL control becomes the code SDL itself takes for it on a pad that follows
//   the kernel's gamepad API (SDL's LINUX_JoystickGetGamepadMapping). Pads without BTN_GAMEPAD
//   (generic HID joysticks, which SDL maps from its database) are left as they are.
// - Windows: XInput, for the Xbox pads (and XInput ones): SDL's names are XInput's there but for
//   the four face buttons. A Switch Pro Controller: DirectInput, where Windows lists it paired by
//   Bluetooth as "Wireless Gamepad" (bug report #508, its log lists only `DInput/0/Wireless
//   Gamepad` and a WGInput "HID-compliant game controller"). Other pads (PlayStation) are left as
//   they are.

import fs from "fs";
import path from "path";

/**
 * Whether Brawlback's Dolphin of `release` (its client's tag) reads controllers through SDL. Not
 * known (no release given): taken as yes, the mapping is carried as it is.
 */
export function brawlbackReadsSdl(release: string | undefined): boolean {
  return !/^v?1\.0\.[0-2]$/.test(release ?? "");
}

/** A carried device and its controls under the names of the backend it is read through there. */
export type MovedDevice = {
  device: string;
  /** Our SDL control name -> the expression for it there; a control missing here is not moved. */
  controls: Map<string, string>;
};

/** `SDL/<id>/<name>` split up, or null for another backend. */
export function parseSdlDevice(device: string): { id: number; name: string } | null {
  const match = /^SDL\/(\d+)\/(.+)$/.exec(device.trim());
  return match ? { id: Number(match[1]), name: match[2] } : null;
}

const quoted = (name: string) => `\`${name}\``;

// ---- Linux: evdev ----

const BTN_JOYSTICK = 0x120;
const BTN_GAMEPAD = 0x130;
const ABS_MISC = 0x28;
const INPUT_PROP_BUTTONPAD = 0x02;
const INPUT_PROP_ACCELEROMETER = 0x06;
const FF_RUMBLE = 0x50;

const VENDOR_SONY = 0x054c;
const VENDOR_NINTENDO = 0x057e;

/** libevdev's names of the keys a gamepad uses (Dolphin's evdev backend drops the BTN_ prefix). */
const KEY_NAMES: Record<number, string> = {
  0x130: "SOUTH",
  0x131: "EAST",
  0x132: "C",
  0x133: "NORTH",
  0x134: "WEST",
  0x135: "Z",
  0x136: "TL",
  0x137: "TR",
  0x138: "TL2",
  0x139: "TR2",
  0x13a: "SELECT",
  0x13b: "START",
  0x13c: "MODE",
  0x13d: "THUMBL",
  0x13e: "THUMBR",
  0x220: "DPAD_UP",
  0x221: "DPAD_DOWN",
  0x222: "DPAD_LEFT",
  0x223: "DPAD_RIGHT",
  0x2c0: "TRIGGER_HAPPY1",
  0x2c1: "TRIGGER_HAPPY2",
  0x2c2: "TRIGGER_HAPPY3",
  0x2c3: "TRIGGER_HAPPY4",
};

const ABS = {
  X: 0x00,
  Y: 0x01,
  Z: 0x02,
  RX: 0x03,
  RY: 0x04,
  RZ: 0x05,
  GAS: 0x09,
  BRAKE: 0x0a,
} as const;
const ABS_HAT0X = 0x10;
const ABS_HAT0Y = 0x11;
const ABS_HAT2X = 0x14;
const ABS_HAT2Y = 0x15;

/** One /dev/input/event* node as sysfs describes it. */
export type EvdevNode = {
  event: number;
  name: string;
  uniq: string;
  phys: string;
  vendor: number;
  keys: Set<number>;
  abs: Set<number>;
  ff: Set<number>;
  props: Set<number>;
};

/** A sysfs capability bitmap ("1f 0 7fff": hex words of 64 bits, the highest first) as bit numbers. */
export function parseBitmap(text: string): Set<number> {
  const bits = new Set<number>();
  const words = text.trim().split(/\s+/).filter(Boolean).reverse();
  words.forEach((word, index) => {
    let value = BigInt(`0x${word}`);
    for (let bit = 0; value > 0n; bit++, value >>= 1n) {
      if (value & 1n) {
        bits.add(index * 64 + bit);
      }
    }
  });
  return bits;
}

/** Every evdev node under `sysInput` (/sys/class/input), in event number order. */
export async function readEvdevNodes(sysInput = "/sys/class/input"): Promise<EvdevNode[]> {
  const entries = await fs.promises.readdir(sysInput).catch(() => [] as string[]);
  const nodes: EvdevNode[] = [];
  for (const entry of entries) {
    const event = /^event(\d+)$/.exec(entry);
    if (!event) {
      continue;
    }
    const device = path.join(sysInput, entry, "device");
    const read = (file: string) =>
      fs.promises.readFile(path.join(device, file), "utf8").then(
        (text) => text.trim(),
        () => "",
      );
    nodes.push({
      event: Number(event[1]),
      name: (await read("name")).trim(),
      uniq: await read("uniq"),
      phys: await read("phys"),
      vendor: parseInt((await read("id/vendor")) || "0", 16),
      keys: parseBitmap(await read("capabilities/key")),
      abs: parseBitmap(await read("capabilities/abs")),
      ff: parseBitmap(await read("capabilities/ff")),
      props: parseBitmap(await read("properties")),
    });
  }
  return nodes.sort((a, b) => a.event - b.event);
}

/**
 * Dolphin's evdev device names for these nodes (`evdev/<id>/<name>`): nodes of one controller (the
 * same uniq and phys, both set) are one device named after the alphabetically first node; devices
 * of one name count up from 0.
 */
export function evdevDeviceNames(nodes: EvdevNode[]): Map<EvdevNode, string> {
  const groups: EvdevNode[][] = [];
  for (const node of nodes) {
    const group =
      node.uniq !== "" && node.phys !== ""
        ? groups.find((nodesOf) => nodesOf[0].uniq === node.uniq && nodesOf[0].phys === node.phys)
        : undefined;
    if (group) {
      group.push(node);
    } else {
      groups.push([node]);
    }
  }
  const named = new Map<EvdevNode, string>();
  const ids = new Map<string, number>();
  for (const group of groups) {
    const name = group.map((node) => node.name).sort()[0];
    const id = ids.get(name) ?? 0;
    ids.set(name, id + 1);
    for (const node of group) {
      named.set(node, `evdev/${id}/${name}`);
    }
  }
  return named;
}

/** A node SDL takes for a gamepad of the kernel's gamepad API. */
const isGamepad = (node: EvdevNode) =>
  node.keys.has(BTN_GAMEPAD) && !node.props.has(INPUT_PROP_ACCELEROMETER) && !node.props.has(INPUT_PROP_BUTTONPAD);

const words = (name: string) =>
  new Set(
    name
      .toLowerCase()
      .split(/[^a-z0-9]+/)
      .filter((word) => word !== "" && !["controller", "wireless", "wired", "gamepad", "pad"].includes(word)),
  );

/** How much a kernel device looks like the controller SDL names `sdlName`. */
function likeness(sdlName: string, node: EvdevNode): number {
  const sdl = words(sdlName);
  let score = [...words(node.name)].filter((word) => sdl.has(word)).length;
  if (node.vendor === 0x045e && sdl.has("xbox")) {
    score += 2;
  }
  if (node.vendor === VENDOR_SONY && ["ps3", "ps4", "ps5", "dualsense", "dualshock"].some((w) => sdl.has(w))) {
    score += 2;
  }
  if (node.vendor === VENDOR_NINTENDO && ["nintendo", "switch", "joy"].some((w) => sdl.has(w))) {
    score += 2;
  }
  return score;
}

/**
 * The gamepad node SDL calls `SDL/<id>/<name>`: of the gamepads most like that name, the id-th (or
 * the first), in event number order.
 */
export function pickEvdevPad(sdl: { id: number; name: string }, nodes: EvdevNode[]): EvdevNode | null {
  const pads = nodes.filter(isGamepad);
  if (pads.length === 0) {
    return null;
  }
  const best = Math.max(...pads.map((pad) => likeness(sdl.name, pad)));
  const likest = pads.filter((pad) => likeness(sdl.name, pad) === best);
  return likest[sdl.id] ?? likest[0];
}

/** Our SDL controls as Dolphin's evdev backend names them on this node (mirrors SDL's own guess). */
export function evdevControls(node: EvdevNode): Map<string, string> {
  const sensibleNames = !node.keys.has(BTN_JOYSTICK);
  const sortedKeys = [...node.keys].sort((a, b) => a - b);
  const button = (code: number): string | null => {
    if (!node.keys.has(code)) {
      return null;
    }
    return sensibleNames && KEY_NAMES[code] ? KEY_NAMES[code] : `Button ${sortedKeys.indexOf(code)}`;
  };
  const axes = [...node.abs].filter((code) => code < ABS_MISC).sort((a, b) => a - b);
  const axis = (code: number, sign: "+" | "-"): string | null =>
    node.abs.has(code) && code < ABS_MISC ? `Axis ${axes.indexOf(code)}${sign}` : null;
  const fullAxis = (code: number, sign: "+" | "-"): string | null => {
    const half = axis(code, sign);
    return half === null ? null : `Full ${half}`;
  };
  const firstAxis = (...codes: number[]) => codes.find((code) => node.abs.has(code));

  const controls = new Map<string, string>();
  const set = (sdlName: string, name: string | null) => {
    if (name !== null) {
      controls.set(sdlName, quoted(name));
    }
  };

  // Face buttons: SDL's positions. Xbox pads (xpad and the like) send BTN_X / BTN_Y (0x133 / 0x134)
  // for X (west) and Y (north); Sony's and Nintendo's drivers follow the gamepad API's positions.
  const positional = node.vendor === VENDOR_SONY || node.vendor === VENDOR_NINTENDO;
  set("Button S", button(0x130));
  set("Button E", button(0x131));
  set("Button W", button(positional ? 0x134 : 0x133));
  set("Button N", button(positional ? 0x133 : 0x134));
  set("Back", button(0x13a));
  set("Start", button(0x13b));
  set("Guide", button(0x13c));
  set("Thumb L", button(0x13d));
  set("Thumb R", button(0x13e));
  set("Shoulder L", button(0x136));
  set("Shoulder R", button(0x137));

  // Triggers: an axis from released to pressed (Dolphin's "Full" input), else a button.
  const triggers: [string, number | undefined, number][] = [
    ["Trigger L", firstAxis(ABS_HAT2Y, ABS.BRAKE, ABS.Z), 0x138],
    ["Trigger R", firstAxis(ABS_HAT2X, ABS.GAS, ABS.RZ), 0x139],
  ];
  for (const [sdlName, code, fallback] of triggers) {
    set(sdlName, code !== undefined ? fullAxis(code, "+") : button(fallback));
  }

  // D-pad: four buttons, else the hat's axes (-1 up/left), else xpad's TRIGGER_HAPPY1-4.
  const dpadButtons = [0x220, 0x221, 0x222, 0x223];
  if (dpadButtons.every((code) => node.keys.has(code))) {
    set("Pad N", button(0x220));
    set("Pad S", button(0x221));
    set("Pad W", button(0x222));
    set("Pad E", button(0x223));
  } else if (node.abs.has(ABS_HAT0X) && node.abs.has(ABS_HAT0Y)) {
    set("Pad N", axis(ABS_HAT0Y, "-"));
    set("Pad S", axis(ABS_HAT0Y, "+"));
    set("Pad W", axis(ABS_HAT0X, "-"));
    set("Pad E", axis(ABS_HAT0X, "+"));
  } else if ([0x2c0, 0x2c1, 0x2c2, 0x2c3].every((code) => node.keys.has(code))) {
    set("Pad W", button(0x2c0));
    set("Pad E", button(0x2c1));
    set("Pad N", button(0x2c2));
    set("Pad S", button(0x2c3));
  }

  // Sticks. SDL's (and XInput's) Y+ is up; evdev's is down.
  const sticks: [string, number | undefined, number | undefined][] = [
    ["Left", node.abs.has(ABS.X) && node.abs.has(ABS.Y) ? ABS.X : undefined, ABS.Y],
    [
      "Right",
      node.abs.has(ABS.RX) && node.abs.has(ABS.RY)
        ? ABS.RX
        : node.abs.has(ABS.Z) && node.abs.has(ABS.RZ)
        ? ABS.Z
        : undefined,
      node.abs.has(ABS.RX) && node.abs.has(ABS.RY) ? ABS.RY : ABS.RZ,
    ],
  ];
  for (const [stick, x, y] of sticks) {
    if (x === undefined || y === undefined) {
      continue;
    }
    for (const [sdlSign, sign] of [
      ["+", "+"],
      ["-", "-"],
    ] as const) {
      set(`${stick} X${sdlSign}`, axis(x, sign));
      set(`Full ${stick} X${sdlSign}`, fullAxis(x, sign));
    }
    for (const [sdlSign, sign] of [
      ["+", "-"],
      ["-", "+"],
    ] as const) {
      set(`${stick} Y${sdlSign}`, axis(y, sign));
      set(`Full ${stick} Y${sdlSign}`, fullAxis(y, sign));
    }
  }

  if (node.ff.has(FF_RUMBLE)) {
    set("Motor L", "Strong");
    set("Motor R", "Weak");
    controls.set("Motor", `${quoted("Strong")} | ${quoted("Weak")}`);
  }
  return controls;
}

// ---- Windows: XInput ----

/** An SDL controller that Windows also reads through XInput: Xbox pads and XInput ones. */
export const readsAsXInput = (sdlName: string) => /xbox|xinput/i.test(sdlName);

/** Our SDL controls under XInput's names: the same but the face buttons. */
export function xinputControls(): Map<string, string> {
  const controls = new Map<string, string>();
  const same = [
    "Back",
    "Start",
    "Guide",
    "Thumb L",
    "Thumb R",
    "Shoulder L",
    "Shoulder R",
    "Pad N",
    "Pad S",
    "Pad W",
    "Pad E",
    "Trigger L",
    "Trigger R",
    "Motor L",
    "Motor R",
  ];
  for (const name of same) {
    controls.set(name, quoted(name));
  }
  for (const stick of ["Left X", "Left Y", "Right X", "Right Y"]) {
    for (const sign of ["+", "-"]) {
      controls.set(`${stick}${sign}`, quoted(`${stick}${sign}`));
      controls.set(`Full ${stick}${sign}`, quoted(`Full ${stick}${sign}`));
    }
  }
  controls.set("Button S", quoted("Button A"));
  controls.set("Button E", quoted("Button B"));
  controls.set("Button W", quoted("Button X"));
  controls.set("Button N", quoted("Button Y"));
  controls.set("Motor", `${quoted("Motor L")} | ${quoted("Motor R")}`);
  return controls;
}

// ---- Windows: DirectInput, for a Switch Pro Controller ----

/** SDL's name of a Switch Pro Controller (and the pads that pass for one: 057E:2009). */
export const isSwitchPro = (sdlName: string) => /^Nintendo Switch Pro Controller$/i.test(sdlName.trim());

/**
 * Our SDL controls as Dolphin's DirectInput backend names them on a Switch Pro Controller paired
 * by Bluetooth. Windows reads it from the pad's own simple report (0x3F): SDL's own DirectInput
 * mapping of it (SDL_gamepad_db.h, 030000007e0500000920...) gives the buttons (0-3 B A Y X, i.e.
 * south east west north; 4-5 L R; 6-7 ZL ZR, buttons there; 8-9 minus plus; 10-11 the sticks; 12
 * home; 13 capture) and the hat as the D-pad. Its four axes are the sticks: X and Y, then Rx and
 * Ry by Bluetooth (Z and Rz in its USB descriptor), so the right stick is read from either pair,
 * only one of which the pad has. Y+ is down there (SDL's simple-mode reading does not invert it).
 * The simple report's sticks reach about half of their range (SDL starts its own scaling of them at
 * half, and players read it so through Windows), so the sticks are read twice as far.
 */
export function dinputSwitchProControls(): Map<string, string> {
  const controls = new Map<string, string>();
  const buttons: [string, number][] = [
    ["Button S", 0],
    ["Button E", 1],
    ["Button W", 2],
    ["Button N", 3],
    ["Shoulder L", 4],
    ["Shoulder R", 5],
    ["Trigger L", 6],
    ["Trigger R", 7],
    ["Back", 8],
    ["Start", 9],
    ["Thumb L", 10],
    ["Thumb R", 11],
    ["Guide", 12],
    ["Misc 1", 13],
  ];
  for (const [sdlName, index] of buttons) {
    controls.set(sdlName, quoted(`Button ${index}`));
  }
  controls.set("Full Trigger L", quoted("Button 6"));
  controls.set("Full Trigger R", quoted("Button 7"));
  for (const direction of ["N", "E", "S", "W"]) {
    controls.set(`Pad ${direction}`, quoted(`Hat 0 ${direction}`));
  }
  const far = (axes: string[]) => {
    const either = axes.map(quoted).join(" | ");
    return axes.length > 1 ? `(${either}) * 2` : `${either} * 2`;
  };
  const sticks: [string, string[], string[]][] = [
    // SDL's control, then DirectInput's axes for its + and its - (Y flipped).
    ["Left X", ["Axis X+"], ["Axis X-"]],
    ["Left Y", ["Axis Y-"], ["Axis Y+"]],
    ["Right X", ["Axis Xr+", "Axis Z+"], ["Axis Xr-", "Axis Z-"]],
    ["Right Y", ["Axis Yr-", "Axis Zr-"], ["Axis Yr+", "Axis Zr+"]],
  ];
  for (const [sdlName, plus, minus] of sticks) {
    controls.set(`${sdlName}+`, far(plus));
    controls.set(`${sdlName}-`, far(minus));
    // A whole axis as one input (released at its middle): not scaled, that would move its middle.
    controls.set(`Full ${sdlName}+`, plus.map((axis) => quoted(`Full ${axis}`)).join(" | "));
    controls.set(`Full ${sdlName}-`, minus.map((axis) => quoted(`Full ${axis}`)).join(" | "));
  }
  return controls;
}

// ---- the move ----

/**
 * Where an SDL device is read in a Dolphin without SDL on this system, or null when it cannot be
 * moved (another OS, a pad of no known layout, no such pad plugged in).
 */
export async function moveSdlDevice(
  device: string,
  opts: { platform?: NodeJS.Platform; sysInput?: string } = {},
): Promise<MovedDevice | null> {
  const sdl = parseSdlDevice(device);
  if (!sdl) {
    return null;
  }
  const platform = opts.platform ?? process.platform;
  if (platform === "win32") {
    if (readsAsXInput(sdl.name)) {
      return { device: `XInput/${sdl.id}/Gamepad`, controls: xinputControls() };
    }
    if (isSwitchPro(sdl.name)) {
      return { device: `DInput/${sdl.id}/Wireless Gamepad`, controls: dinputSwitchProControls() };
    }
    return null;
  }
  if (platform === "linux") {
    const nodes = await readEvdevNodes(opts.sysInput);
    const pad = pickEvdevPad(sdl, nodes);
    if (!pad) {
      return null;
    }
    const name = evdevDeviceNames(nodes).get(pad);
    return name ? { device: name, controls: evdevControls(pad) } : null;
  }
  return null;
}

/**
 * One mapping expression with the controls of `from` (the section's device, or named with it as
 * `` `SDL/0/...:Button S` ``) renamed; controls the move has no name for stay as they are.
 */
export function moveExpression(expression: string, from: string, moved: MovedDevice): string {
  const rename = (name: string): string | null => {
    const colon = name.lastIndexOf(":");
    if (colon > 0) {
      if (name.slice(0, colon) !== from) {
        return null;
      }
      const control = moved.controls.get(name.slice(colon + 1));
      // A device-qualified name stays one, on the new device.
      return control && /^`[^`]*`$/.test(control) ? quoted(`${moved.device}:${control.slice(1, -1)}`) : null;
    }
    const control = moved.controls.get(name);
    return control ? (/^`[^`]*`$/.test(control) ? control : `(${control})`) : null;
  };
  // Quoted names, and bare ones (Dolphin writes `Start` unquoted); not $variables or functions.
  return expression.replace(/`([^`]*)`|(?<![\w$!])([A-Za-z][A-Za-z0-9_]*)(?![\w(])/g, (whole, inQuotes, bare) => {
    const name = (inQuotes ?? bare) as string;
    return rename(name) ?? whole;
  });
}

/** A mapping section's lines (`Key = value`) moved to the new device: its Device line and its controls. */
export function moveSectionLines(lines: string[], from: string, moved: MovedDevice): string[] {
  return lines.map((line) => {
    const at = line.indexOf("=");
    if (at <= 0) {
      return line;
    }
    const key = line.slice(0, at).trim();
    const value = line.slice(at + 1).trim();
    if (key.toLowerCase() === "device") {
      return value === from ? `${key} = ${moved.device}` : line;
    }
    const next = moveExpression(value, from, moved);
    return next === value ? line : `${key} = ${next}`;
  });
}
