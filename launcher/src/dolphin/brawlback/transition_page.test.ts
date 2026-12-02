import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { controllerIsHeldByOurGame } from "./controls";
import {
  TRANSITION_DEFAULT_COLOR,
  transitionHtml,
  transitionOpponents,
  transitionPhaseText,
  TransitionWords,
} from "./transition_page";

describe("the hand-over window's page", () => {
  it("says what the sidebar's Brawlback match box says: the name, the opponents, what it waits on", () => {
    const page = transitionHtml({ opponents: ["Zigs", "Kim"], phase: "closing" });
    expect(page).toContain(">Brawlback<");
    expect(page).toContain(">vs Zigs &amp; Kim<");
    expect(page).toContain(`>${TransitionWords.opening}<`);
    expect(transitionHtml({ opponents: ["Zigs"], phase: "synchronizing" })).toContain(">Connecting...<");
    expect(transitionOpponents({ opponents: [] })).toBe("");
    expect((["closing", "starting"] as const).map(transitionPhaseText)).toEqual([
      "Starting Dolphin…",
      "Starting Dolphin…",
    ]);
    expect(transitionPhaseText("connecting")).toBe("Connecting...");
  });

  it("is a page that loads and runs nothing, with a name from Brawlback's server shown as text", () => {
    const page = transitionHtml({ opponents: ['<img src=x onerror="alert(1)">'], phase: "starting" });
    expect(page).not.toContain("<img");
    expect(page).toContain("&lt;img src=x onerror=&quot;alert(1)&quot;&gt;");
    expect(page).not.toMatch(/<script|https?:\/\//);
    expect(page).toContain("default-src 'none'");
  });

  it("takes the launcher's Theme Color, and the default for anything that is not a colour", () => {
    expect(transitionHtml({ opponents: [], phase: "starting" }, "#ff8800")).toContain("border: 2px solid #ff8800");
    for (const bad of [null, undefined, "", "red; background: url(x)"]) {
      expect(transitionHtml({ opponents: [], phase: "starting" }, bad)).toContain(
        `border: 2px solid ${TRANSITION_DEFAULT_COLOR}`,
      );
    }
  });
});

describe("whether Brawlback's Dolphin has to wait for our game to be gone", () => {
  let ours: string;
  const config = (name: string, text: string) => fs.promises.writeFile(path.join(ours, "Config", name), text);
  const picked = async (pad: number) => {
    const file = path.join(ours, "Online", "css-picks", `${pad}.ini`);
    await fs.promises.mkdir(path.dirname(file), { recursive: true });
    await fs.promises.writeFile(file, "[Pick]\n");
  };

  beforeEach(async () => {
    ours = await fs.promises.mkdtemp(path.join(os.tmpdir(), "bb-held-"));
    await fs.promises.mkdir(path.join(ours, "Config"), { recursive: true });
  });
  afterEach(async () => {
    await fs.promises.rm(ours, { recursive: true, force: true });
  });

  it("does for the GameCube adapter (our default for a port) and for a real Wii Remote", async () => {
    expect(await controllerIsHeldByOurGame(ours)).toBe(true);
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 12\n");
    expect(await controllerIsHeldByOurGame(ours)).toBe(true);
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 0\nSIDevice3 = 0\n");
    await config("WiimoteNew.ini", "[Wiimote1]\nSource = 2\n");
    await picked(5);
    expect(await controllerIsHeldByOurGame(ours)).toBe(true);
  });

  it("does not for a controller Dolphin reads beside other programs, or the keyboard", async () => {
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 6\nSIDevice1 = 12\n");
    await config("GCPadNew.ini", "[GCPad1]\nDevice = XInput/0/Gamepad\n");
    expect(await controllerIsHeldByOurGame(ours)).toBe(false);
    // The player's own port counts, not another one that is on the adapter.
    await picked(2);
    expect(await controllerIsHeldByOurGame(ours)).toBe(true);
    await picked(1);
    await new Promise((resolve) => setTimeout(resolve, 20));
    await fs.promises.utimes(path.join(ours, "Online", "css-picks", "1.ini"), new Date(), new Date(Date.now() + 5000));
    expect(await controllerIsHeldByOurGame(ours)).toBe(false);
    // An emulated Wii Remote (a keyboard, a controller).
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 0\nSIDevice3 = 0\n");
    await config("WiimoteNew.ini", "[Wiimote1]\nSource = 1\nDevice = DInput/0/Keyboard Mouse\n");
    expect(await controllerIsHeldByOurGame(ours, "wiimote")).toBe(false);
    // Unless Bluetooth is handed to the emulated Wii whole.
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 0\n[BluetoothPassthrough]\nEnabled = True\n");
    expect(await controllerIsHeldByOurGame(ours, "wiimote")).toBe(true);
  });
});
