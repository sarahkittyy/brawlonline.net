import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type { EvdevNode } from "./sdl_mapping";
import {
  brawlbackReadsSdl,
  evdevControls,
  evdevDeviceNames,
  moveExpression,
  moveSdlDevice,
  moveSectionLines,
  parseBitmap,
  pickEvdevPad,
  readEvdevNodes,
} from "./sdl_mapping";

/** Bit numbers as sysfs prints a capability bitmap. */
function bitmap(bits: number[]): string {
  if (bits.length === 0) {
    return "0";
  }
  const words: bigint[] = new Array(Math.floor(Math.max(...bits) / 64) + 1).fill(0n);
  for (const bit of bits) {
    words[Math.floor(bit / 64)] |= 1n << BigInt(bit % 64);
  }
  return words
    .reverse()
    .map((word) => word.toString(16))
    .join(" ");
}

type FakeNode = {
  name: string;
  vendor?: number;
  uniq?: string;
  phys?: string;
  keys?: number[];
  abs?: number[];
  ff?: number[];
  props?: number[];
};

async function fakeSysfs(root: string, nodes: Record<number, FakeNode>) {
  for (const [event, node] of Object.entries(nodes)) {
    const device = path.join(root, `event${event}`, "device");
    await fs.promises.mkdir(path.join(device, "capabilities"), {
      recursive: true,
    });
    await fs.promises.mkdir(path.join(device, "id"), { recursive: true });
    const write = (file: string, text: string) => fs.promises.writeFile(path.join(device, file), `${text}\n`);
    await write("name", node.name);
    await write("uniq", node.uniq ?? "");
    await write("phys", node.phys ?? `usb-0000:00:14.0-${event}/input0`);
    await write("id/vendor", (node.vendor ?? 0).toString(16).padStart(4, "0"));
    await write("capabilities/key", bitmap(node.keys ?? []));
    await write("capabilities/abs", bitmap(node.abs ?? []));
    await write("capabilities/ff", bitmap(node.ff ?? []));
    await write("properties", bitmap(node.props ?? []));
  }
  // Not evdev nodes: skipped.
  await fs.promises.mkdir(path.join(root, "input7"), { recursive: true });
  await fs.promises.mkdir(path.join(root, "js0"), { recursive: true });
}

/** xpad's Xbox Series X|S pad (USB): its keys incl. KEY_RECORD (Share), two sticks, triggers Z/RZ and the hat. */
const XPAD_SERIES: FakeNode = {
  name: "Microsoft Xbox Series S|X Controller",
  vendor: 0x045e,
  keys: [0xa7, 0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e],
  abs: [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x10, 0x11],
  ff: [0x50, 0x51, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x60],
};
const KEYBOARD: FakeNode = {
  name: "AT Translated Set 2 keyboard",
  keys: Array.from({ length: 120 }, (_, i) => i + 1),
};
const MOUSE: FakeNode = {
  name: "Logitech USB Optical Mouse",
  keys: [0x110, 0x111, 0x112],
};

/** Bug report #502's port 1 (Linux, Xbox Series X pad through SDL), as written by our Dolphin. */
const REPORT_502 = [
  "Device = SDL/0/Xbox Series X Controller",
  "Buttons/A = `Button S`",
  "Buttons/B = `Button E`",
  "Buttons/X = `Button W`",
  "Buttons/Y = `Button N`",
  "Buttons/Z = `Shoulder R`",
  "Buttons/Start = Start",
  "Main Stick/Up = `Left Y+`",
  "Main Stick/Down = `Left Y-`",
  "Main Stick/Left = `Left X-`",
  "Main Stick/Right = `Left X+`",
  "Main Stick/Modifier = `Shift`",
  "Main Stick/Calibration = 100.00 101.96 105.98 103.79",
  "C-Stick/Up = `Right Y+`",
  "C-Stick/Down = `Right Y-`",
  "C-Stick/Left = `Right X-`",
  "C-Stick/Right = `Right X+`",
  "Triggers/L = `Trigger R`",
  "Triggers/R = `Trigger L`",
  "D-Pad/Up = `Pad N`",
  "D-Pad/Down = `Pad S`",
  "D-Pad/Left = `Pad W`",
  "D-Pad/Right = `Pad E`",
  "Main Stick/Dead Zone = 10.",
];

describe("an SDL controller in a Brawlback Dolphin without SDL (bug #502)", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "bb-sdl-"));
  });
  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  it("applies to Brawlback v1.0.0 to v1.0.2 only (no SDL before Brawlback-Dolphin e4f25d9)", () => {
    for (const release of ["v1.0.0", "v1.0.1", "v1.0.2", "1.0.2"]) {
      expect(brawlbackReadsSdl(release)).toBe(false);
    }
    for (const release of ["v1.0.3", "v1.1.0", "v2.0.0", undefined]) {
      expect(brawlbackReadsSdl(release)).toBe(true);
    }
  });

  it("reads sysfs capability bitmaps (64-bit words, the highest first)", () => {
    // xpad's Xbox 360 pad, as /sys/class/input/input*/capabilities/key prints it.
    expect([...parseBitmap("7cdb000000000000 0 0 0 0")].sort((a, b) => a - b)).toEqual([
      0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e,
    ]);
    expect([...parseBitmap("3003f")]).toEqual([0, 1, 2, 3, 4, 5, 16, 17]);
    expect(parseBitmap("0").size).toBe(0);
    expect(parseBitmap("").size).toBe(0);
  });

  it("moves the report's Xbox Series X mapping to evdev: the pad its Dolphin listed, every control", async () => {
    const sys = path.join(dir, "input");
    await fakeSysfs(sys, { 2: KEYBOARD, 5: MOUSE, 11: XPAD_SERIES });
    const moved = await moveSdlDevice("SDL/0/Xbox Series X Controller", {
      platform: "linux",
      sysInput: sys,
    });
    expect(moved?.device).toBe("evdev/0/Microsoft Xbox Series S|X Controller");
    expect(moveSectionLines(REPORT_502, "SDL/0/Xbox Series X Controller", moved!)).toEqual([
      "Device = evdev/0/Microsoft Xbox Series S|X Controller",
      "Buttons/A = `SOUTH`",
      "Buttons/B = `EAST`",
      // xpad sends X (west) as BTN_X = BTN_NORTH, Y (north) as BTN_Y = BTN_WEST, as SDL reads them.
      "Buttons/X = `NORTH`",
      "Buttons/Y = `WEST`",
      "Buttons/Z = `TR`",
      "Buttons/Start = `START`",
      // Axes count up over the node's axes: X Y Z RX RY RZ HAT0X HAT0Y. evdev's Y is down.
      "Main Stick/Up = `Axis 1-`",
      "Main Stick/Down = `Axis 1+`",
      "Main Stick/Left = `Axis 0-`",
      "Main Stick/Right = `Axis 0+`",
      "Main Stick/Modifier = `Shift`",
      "Main Stick/Calibration = 100.00 101.96 105.98 103.79",
      "C-Stick/Up = `Axis 4-`",
      "C-Stick/Down = `Axis 4+`",
      "C-Stick/Left = `Axis 3-`",
      "C-Stick/Right = `Axis 3+`",
      // Triggers released to pressed: Dolphin's full-surface input of the axis.
      "Triggers/L = `Full Axis 5+`",
      "Triggers/R = `Full Axis 2+`",
      "D-Pad/Up = `Axis 7-`",
      "D-Pad/Down = `Axis 7+`",
      "D-Pad/Left = `Axis 6-`",
      "D-Pad/Right = `Axis 6+`",
      "Main Stick/Dead Zone = 10.",
    ]);
  });

  it("no gamepad plugged in, or one of no known layout: nothing is moved", async () => {
    const sys = path.join(dir, "input");
    await fakeSysfs(sys, {
      2: KEYBOARD,
      // A generic HID joystick: BTN_JOYSTICK codes, mapped by SDL from its database.
      9: {
        name: "DragonRise Inc. Generic USB Joystick",
        keys: [0x120, 0x121, 0x122, 0x123],
        abs: [0, 1],
      },
    });
    expect(
      await moveSdlDevice("SDL/0/Generic USB Joystick", {
        platform: "linux",
        sysInput: sys,
      }),
    ).toBeNull();
    expect(
      await moveSdlDevice("SDL/0/Xbox Series X Controller", {
        platform: "linux",
        sysInput: path.join(dir, "none"),
      }),
    ).toBeNull();
    // Not SDL, or macOS (no crossplay there).
    expect(
      await moveSdlDevice("evdev/0/Microsoft X-Box 360 pad", {
        platform: "linux",
        sysInput: sys,
      }),
    ).toBeNull();
    expect(
      await moveSdlDevice("SDL/0/Xbox Series X Controller", {
        platform: "darwin",
      }),
    ).toBeNull();
  });

  it("PlayStation and Nintendo pads: the gamepad API's positions; their nodes are one device", async () => {
    const sys = path.join(dir, "input");
    const ds = {
      vendor: 0x054c,
      uniq: "a0:ab:51:00:00:01",
      phys: "usb-0000:00:14.0-2/input3",
    };
    await fakeSysfs(sys, {
      20: {
        name: "Sony Interactive Entertainment Wireless Controller Touchpad",
        ...ds,
        keys: [0x110, 0x145, 0x14a],
        abs: [0, 1, 0x2f, 0x35, 0x36, 0x39],
        props: [0x00, 0x02],
      },
      21: {
        name: "Sony Interactive Entertainment Wireless Controller Motion Sensors",
        ...ds,
        abs: [0, 1, 2, 3, 4, 5],
        props: [0x06],
      },
      22: {
        name: "Sony Interactive Entertainment Wireless Controller",
        ...ds,
        keys: [0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e],
        abs: [0, 1, 2, 3, 4, 5, 0x10, 0x11],
        ff: [0x50],
      },
    });
    const moved = await moveSdlDevice("SDL/0/PS4 Controller", {
      platform: "linux",
      sysInput: sys,
    });
    // Named after the alphabetically first of its nodes, as Dolphin's evdev backend does.
    expect(moved?.device).toBe("evdev/0/Sony Interactive Entertainment Wireless Controller");
    expect(moved?.controls.get("Button W")).toBe("`WEST`");
    expect(moved?.controls.get("Button N")).toBe("`NORTH`");
    // The analog triggers win over their buttons; rumble is evdev's Strong and Weak.
    expect(moved?.controls.get("Trigger L")).toBe("`Full Axis 2+`");
    expect(moveExpression("`Motor`", "SDL/0/PS4 Controller", moved!)).toBe("(`Strong` | `Weak`)");
  });

  it("a pad of D-pad buttons and button triggers, and one of BTN_JOYSTICK codes, by number", () => {
    const node = (keys: number[], abs: number[]): EvdevNode => ({
      event: 0,
      name: "pad",
      uniq: "",
      phys: "",
      vendor: 0x057e,
      keys: new Set(keys),
      abs: new Set(abs),
      ff: new Set(),
      props: new Set(),
    });
    const pro = evdevControls(
      node(
        [0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x220, 0x221, 0x222, 0x223],
        [0, 1, 3, 4],
      ),
    );
    expect(pro.get("Trigger L")).toBe("`TL2`");
    expect(pro.get("Pad W")).toBe("`DPAD_LEFT`");
    expect(pro.get("Right Y+")).toBe("`Axis 3-`");
    const joystickToo = evdevControls(node([0x120, 0x130, 0x131], [0, 1]));
    expect(joystickToo.get("Button S")).toBe("`Button 1`");
  });

  it("picks the pad most like SDL's name, then by SDL's number among alike ones", () => {
    const pad = (event: number, name: string, vendor: number): EvdevNode => ({
      event,
      name,
      uniq: "",
      phys: "",
      vendor,
      keys: new Set([0x130]),
      abs: new Set([0, 1]),
      ff: new Set(),
      props: new Set(),
    });
    const pads = [
      pad(3, "Nintendo Co., Ltd. Pro Controller", 0x057e),
      pad(4, "Microsoft X-Box 360 pad", 0x045e),
      pad(6, "Microsoft X-Box 360 pad", 0x045e),
    ];
    expect(pickEvdevPad({ id: 0, name: "Nintendo Switch Pro Controller" }, pads)?.event).toBe(3);
    expect(pickEvdevPad({ id: 0, name: "Xbox 360 Controller" }, pads)?.event).toBe(4);
    expect(pickEvdevPad({ id: 1, name: "Xbox 360 Controller" }, pads)?.event).toBe(6);
    expect([...evdevDeviceNames(pads).values()]).toEqual([
      "evdev/0/Nintendo Co., Ltd. Pro Controller",
      "evdev/0/Microsoft X-Box 360 pad",
      "evdev/1/Microsoft X-Box 360 pad",
    ]);
  });

  it("Windows: an Xbox or XInput pad becomes XInput's, other pads stay", async () => {
    const moved = await moveSdlDevice("SDL/0/Xbox One Controller", {
      platform: "win32",
    });
    expect(moved?.device).toBe("XInput/0/Gamepad");
    expect(
      moveSectionLines(
        [
          "Device = SDL/0/Xbox One Controller",
          "Buttons/A = `Button S`",
          "Buttons/Start = Start",
          "Main Stick/Up = `Left Y+`",
          "Triggers/L = `Trigger L`",
        ],
        "SDL/0/Xbox One Controller",
        moved!,
      ),
    ).toEqual([
      "Device = XInput/0/Gamepad",
      "Buttons/A = `Button A`",
      "Buttons/Start = `Start`",
      "Main Stick/Up = `Left Y+`",
      "Triggers/L = `Trigger L`",
    ]);
    expect((await moveSdlDevice("SDL/0/XInput Controller #1", { platform: "win32" }))?.device).toBe("XInput/0/Gamepad");
    expect(await moveSdlDevice("SDL/0/PS4 Controller", { platform: "win32" })).toBeNull();
  });

  it("Windows: a Switch Pro Controller becomes DirectInput's Wireless Gamepad (bug #508)", async () => {
    const from = "SDL/0/Nintendo Switch Pro Controller";
    const moved = await moveSdlDevice(from, { platform: "win32" });
    expect(moved?.device).toBe("DInput/0/Wireless Gamepad");
    // The report's own GCPad1 (GIZ#791), less its calibration lines.
    expect(
      moveSectionLines(
        [
          "Device = SDL/0/Nintendo Switch Pro Controller",
          "Buttons/A = `Button E`",
          "Buttons/B = `Button S`",
          "Buttons/X = `Button N`",
          "Buttons/Y = `Button W`",
          "Buttons/Z = `Shoulder R`",
          "Buttons/Start = Start",
          "Main Stick/Up = `Left Y+`",
          "Main Stick/Down = `Left Y-`",
          "Main Stick/Left = `Left X-`",
          "Main Stick/Right = `Left X+`",
          "Main Stick/Modifier = `Shift`",
          "C-Stick/Up = `Right Y+`",
          "C-Stick/Down = `Right Y-`",
          "C-Stick/Left = `Right X-`",
          "C-Stick/Right = `Right X+`",
          "Triggers/L = `Trigger L`",
          "Triggers/R = `Trigger R`",
          "D-Pad/Up = `Pad N`",
          "D-Pad/Right = `Pad E`",
          "Triggers/L-Analog = `Trigger L`",
        ],
        from,
        moved!,
      ),
    ).toEqual([
      "Device = DInput/0/Wireless Gamepad",
      "Buttons/A = `Button 1`",
      "Buttons/B = `Button 0`",
      "Buttons/X = `Button 3`",
      "Buttons/Y = `Button 2`",
      "Buttons/Z = `Button 5`",
      "Buttons/Start = `Button 9`",
      "Main Stick/Up = (`Axis Y-` * 2)",
      "Main Stick/Down = (`Axis Y+` * 2)",
      "Main Stick/Left = (`Axis X-` * 2)",
      "Main Stick/Right = (`Axis X+` * 2)",
      "Main Stick/Modifier = `Shift`",
      "C-Stick/Up = ((`Axis Yr-` | `Axis Zr-`) * 2)",
      "C-Stick/Down = ((`Axis Yr+` | `Axis Zr+`) * 2)",
      "C-Stick/Left = ((`Axis Xr-` | `Axis Z-`) * 2)",
      "C-Stick/Right = ((`Axis Xr+` | `Axis Z+`) * 2)",
      "Triggers/L = `Button 6`",
      "Triggers/R = `Button 7`",
      "D-Pad/Up = `Hat 0 N`",
      "D-Pad/Right = `Hat 0 E`",
      "Triggers/L-Analog = `Button 6`",
    ]);
    expect(moveExpression("`Misc 1` | `Guide` & Back", from, moved!)).toBe("`Button 13` | `Button 12` & `Button 8`");
    expect((await moveSdlDevice("SDL/1/Nintendo Switch Pro Controller", { platform: "win32" }))?.device).toBe(
      "DInput/1/Wireless Gamepad",
    );
  });

  it("renames inside expressions; other devices' controls, variables and functions stay", async () => {
    const sys = path.join(dir, "input");
    await fakeSysfs(sys, { 11: XPAD_SERIES });
    const from = "SDL/0/Xbox Series X Controller";
    const moved = (await moveSdlDevice(from, {
      platform: "linux",
      sysInput: sys,
    }))!;
    expect(moveExpression("`Button S` | Start & !toggle(`Shoulder L`)", from, moved)).toBe(
      "`SOUTH` | `START` & !toggle(`TL`)",
    );
    expect(moveExpression("`SDL/0/Xbox Series X Controller:Button E` + $Start", from, moved)).toBe(
      "`evdev/0/Microsoft Xbox Series S|X Controller:EAST` + $Start",
    );
    expect(moveExpression("`XInput2/0/Virtual core pointer:Click 1` | `Misc 1`", from, moved)).toBe(
      "`XInput2/0/Virtual core pointer:Click 1` | `Misc 1`",
    );
  });

  it("reads real sysfs nodes in event number order", async () => {
    const sys = path.join(dir, "input");
    await fakeSysfs(sys, { 11: XPAD_SERIES, 2: KEYBOARD });
    const nodes = await readEvdevNodes(sys);
    expect(nodes.map((node) => node.event)).toEqual([2, 11]);
    expect(nodes[1].vendor).toBe(0x045e);
    expect(nodes[1].keys.has(0xa7)).toBe(true);
  });
});
