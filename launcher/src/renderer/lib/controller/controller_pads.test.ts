import { afterEach, describe, expect, it } from "vitest";

import type { Held, PadAction, PadDirection } from "./controller_pads";
import { NOTHING_HELD, padKind, PadPresses, readAdapter, readPad, readTilt } from "./controller_pads";
import { NO_CONTROLLERS } from "./use_controller_mode";

const pad = (id: string, mapping: string, pressed: number[], axes: number[] = [0, 0, 0, 0]) =>
  ({
    id,
    mapping,
    axes,
    connected: true,
    buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i), touched: false, value: 0 })),
  } as unknown as Gamepad);

const XBOX = "Xbox 360 Controller (XInput STANDARD GAMEPAD)";
const SWITCH = "Pro Controller (STANDARD GAMEPAD Vendor: 057e Product: 2009)";
const MAYFLASH = "MAYFLASH GameCube Controller Adapter (Vendor: 0079 Product: 1843)";

const held = ({ dir, scroll, actions }: Held) => [dir, scroll, [...actions]];

describe("the triggers and Z", () => {
  it("turn the page as the shoulder buttons do", () => {
    for (const id of [XBOX, SWITCH]) {
      expect(held(readPad(pad(id, "standard", [6])))).toEqual([null, null, ["prevPage"]]);
      expect(held(readPad(pad(id, "standard", [7])))).toEqual([null, null, ["nextPage"]]);
    }
    expect(held(readPad(pad(MAYFLASH, "", [7])))).toEqual([null, null, ["nextPage"]]);
    expect(held(readAdapter(0x0010))).toEqual([null, null, ["nextPage"]]);
  });

  it("count from half of a trigger's way", () => {
    const pulled = (value: number) => {
      const xbox = pad(XBOX, "standard", [7]);
      (xbox.buttons[7] as { value: number }).value = value;
      return held(readPad(xbox))[2];
    };
    expect([0.2, 0.6, 1].map(pulled)).toEqual([[], ["nextPage"], ["nextPage"]]);
  });
});

describe("the main stick's tilt", () => {
  const browserHas = (...pads: Gamepad[]) => ((navigator as any).getGamepads = () => pads);
  afterEach(() => browserHas());

  it("goes any way, at a speed of its own, from the dead zone on", () => {
    browserHas(pad(XBOX, "standard", [], [0.1, 0.1, 0, 0]));
    expect(readTilt(NO_CONTROLLERS)).toEqual({ x: 0, y: 0 });
    browserHas(pad(XBOX, "standard", [], [0.36, -0.48, 0, 0]));
    const { x, y } = readTilt(NO_CONTROLLERS);
    expect([x, y].map((v) => Math.round(v * 1000))).toEqual([300, 400]);
    browserHas(pad(XBOX, "standard", [], [1, 1, 0, 0]));
    const far = readTilt(NO_CONTROLLERS);
    expect(Math.hypot(far.x, far.y)).toBeCloseTo(1);
  });

  it("is the adapter's first, and the D-pad's where no stick is tilted", () => {
    browserHas(pad(XBOX, "standard", [12]));
    expect(readTilt(NO_CONTROLLERS)).toEqual({ x: 0, y: 1 });
    expect(readTilt({ ...NO_CONTROLLERS, buttons: 0x0001 })).toEqual({ x: -1, y: 0 });
    expect(readTilt({ ...NO_CONTROLLERS, buttons: 0x0001, stickX: 100 })).toEqual({ x: 1, y: 0 });
  });
});

describe("the controllers' buttons", () => {
  it("knows the kinds by their names", () => {
    expect(padKind(XBOX)).toBe("standard");
    expect(padKind(SWITCH)).toBe("switch");
    expect(padKind(MAYFLASH)).toBe("gamecube");
    expect(padKind("DualSense Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)")).toBe("playstation");
  });

  it("goes by the letters on each controller: A picks, B goes back", () => {
    expect(held(readPad(pad(XBOX, "standard", [0])))).toEqual([null, null, ["confirm"]]);
    expect(held(readPad(pad(XBOX, "standard", [1])))).toEqual([null, null, ["back"]]);
    expect(held(readPad(pad(SWITCH, "standard", [1])))).toEqual([null, null, ["confirm"]]);
    expect(held(readPad(pad(SWITCH, "standard", [0])))).toEqual([null, null, ["back"]]);
    expect(held(readPad(pad(MAYFLASH, "", [1])))).toEqual([null, null, ["confirm"]]);
    expect(held(readPad(pad(MAYFLASH, "", [2])))).toEqual([null, null, ["back"]]);
  });

  it("moves by the D-pad, the stick (its stronger axis), a hat switch, and scrolls by the right stick", () => {
    expect(held(readPad(pad(XBOX, "standard", [13])))).toEqual(["down", null, []]);
    expect(held(readPad(pad(MAYFLASH, "", [13])))).toEqual(["right", null, []]);
    expect(held(readPad(pad(XBOX, "standard", [], [0.9, -0.6, 0, 0])))).toEqual(["right", null, []]);
    expect(held(readPad(pad(XBOX, "standard", [], [0.4, 0.4, 0, 0])))).toEqual([null, null, []]);
    expect(held(readPad(pad(XBOX, "standard", [], [0, 0, 0, 1])))).toEqual([null, "down", []]);
    const hat = (at: number) => held(readPad(pad("Some Pad", "", [], [0, 0, 0, 0, 0, 0, 0, 0, 0, at])))[0];
    expect([-1, -0.4286, 0.1429, 0.7143, 3.2857, -0.7143].map(hat)).toEqual([
      "up",
      "right",
      "down",
      "left",
      null,
      null,
    ]);
  });

  it("leaves the unknown axes of a controller without the standard layout alone: a trigger rests at -1", () => {
    expect(held(readPad(pad("Some Pad", "", [], [0, 0, 0, -1, -1])))).toEqual([null, null, []]);
  });

  it("reads the GameCube adapter's bits", () => {
    expect(held(readAdapter(0))).toEqual([null, null, []]);
    expect(held(readAdapter(0x0100 | 0x0004))).toEqual(["down", null, ["confirm"]]);
    expect(held(readAdapter(0x0002 << 16))).toEqual([null, "right", []]);
    expect(held(readAdapter(0x0040 | 0x1000))).toEqual([null, null, ["settings", "prevPage"]]);
  });
});

describe("PadPresses", () => {
  const down: Held = { ...NOTHING_HELD, dir: "down" };
  const a: Held = { ...NOTHING_HELD, actions: new Set<PadAction>(["confirm"]) };
  const setup = () => {
    const log: (PadDirection | PadAction)[] = [];
    const scrolls: [PadDirection, number][] = [];
    const presses = new PadPresses({
      move: (dir) => log.push(dir),
      scroll: (dir, ms) => scrolls.push([dir, ms]),
      act: (action) => log.push(action),
    });
    presses.update(NOTHING_HELD, 0);
    return { log, scrolls, presses };
  };

  it("presses a button once, however long it is held", () => {
    const { log, presses } = setup();
    for (const now of [10, 26, 1000]) {
      presses.update(a, now);
    }
    presses.update(NOTHING_HELD, 1010);
    presses.update(a, 1020);
    expect(log).toEqual(["confirm", "confirm"]);
  });

  it("repeats a held direction, after a wait", () => {
    const { log, presses } = setup();
    for (let now = 0; now <= 600; now += 20) {
      presses.update(down, now);
    }
    expect(log).toHaveLength(4);
  });

  it("scrolls by how long the right stick was held, and never leaps after a pause", () => {
    const { log, scrolls, presses } = setup();
    const stick: Held = { ...NOTHING_HELD, scroll: "down" };
    for (const now of [5000, 5016, 5040, 6000]) {
      presses.update(stick, now);
    }
    expect(scrolls).toEqual([
      ["down", 16],
      ["down", 16],
      ["down", 24],
      ["down", 50],
    ]);
    expect(log).toEqual([]);
  });

  it("does nothing with what was already held when it starts: the button that closed the game", () => {
    const { log, presses } = setup();
    presses.ignoreHeld();
    presses.update(a, 10);
    presses.update(a, 500);
    expect(log).toEqual([]);
    presses.update(NOTHING_HELD, 510);
    presses.update(a, 520);
    expect(log).toEqual(["confirm"]);
  });
});
