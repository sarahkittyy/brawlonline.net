import { describe, expect, it } from "vitest";

import type { Held, PadAction, PadDirection } from "./controller_pads";
import { NOTHING_HELD, padKind, PadPresses, readAdapter, readPad } from "./controller_pads";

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

const held = ({ dir, fast, actions }: Held) => [dir, fast, [...actions]];

describe("the controllers' buttons", () => {
  it("knows the kinds by their names", () => {
    expect(padKind(XBOX)).toBe("standard");
    expect(padKind(SWITCH)).toBe("switch");
    expect(padKind(MAYFLASH)).toBe("gamecube");
    expect(padKind("DualSense Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)")).toBe("playstation");
  });

  it("goes by the letters on each controller: A picks, B goes back", () => {
    expect(held(readPad(pad(XBOX, "standard", [0])))).toEqual([null, false, ["confirm"]]);
    expect(held(readPad(pad(XBOX, "standard", [1])))).toEqual([null, false, ["back"]]);
    expect(held(readPad(pad(SWITCH, "standard", [1])))).toEqual([null, false, ["confirm"]]);
    expect(held(readPad(pad(SWITCH, "standard", [0])))).toEqual([null, false, ["back"]]);
    expect(held(readPad(pad(MAYFLASH, "", [1])))).toEqual([null, false, ["confirm"]]);
    expect(held(readPad(pad(MAYFLASH, "", [2])))).toEqual([null, false, ["back"]]);
  });

  it("moves by the D-pad, the stick (its stronger axis), a hat switch, and faster by the right stick", () => {
    expect(held(readPad(pad(XBOX, "standard", [13])))).toEqual(["down", false, []]);
    expect(held(readPad(pad(MAYFLASH, "", [13])))).toEqual(["right", false, []]);
    expect(held(readPad(pad(XBOX, "standard", [], [0.9, -0.6, 0, 0])))).toEqual(["right", false, []]);
    expect(held(readPad(pad(XBOX, "standard", [], [0.4, 0.4, 0, 0])))).toEqual([null, false, []]);
    expect(held(readPad(pad(XBOX, "standard", [], [0, 0, 0, 1])))).toEqual(["down", true, []]);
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
    expect(held(readPad(pad("Some Pad", "", [], [0, 0, 0, -1, -1])))).toEqual([null, false, []]);
  });

  it("reads the GameCube adapter's bits", () => {
    expect(held(readAdapter(0))).toEqual([null, false, []]);
    expect(held(readAdapter(0x0100 | 0x0004))).toEqual(["down", false, ["confirm"]]);
    expect(held(readAdapter(0x0002 << 16))).toEqual(["right", true, []]);
    expect(held(readAdapter(0x0040 | 0x1000))).toEqual([null, false, ["settings", "prevPage"]]);
  });
});

describe("PadPresses", () => {
  const down: Held = { ...NOTHING_HELD, dir: "down" };
  const a: Held = { ...NOTHING_HELD, actions: new Set<PadAction>(["confirm"]) };
  const setup = () => {
    const log: (PadDirection | PadAction)[] = [];
    const presses = new PadPresses({ move: (dir) => log.push(dir), act: (action) => log.push(action) });
    presses.update(NOTHING_HELD, 0);
    return { log, presses };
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
