import fs from "fs";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  brawlbackLayout,
  carryOverControls,
  lastPad,
  NO_TAG,
  ourPad,
  ourTag,
  padNeedsOurGameToLetGo,
  tagFromSave,
} from "./controls";
import { readIniSection, readIniValue, setIniSection } from "./ini_text";
import { saveWithTags } from "./testing";

const NOTAP = "ＮｏＴａｐ";
const NOTAP_PROFILE =
  "00" + "0303040a0b0c000105020270" + "0100050903040204" + "0a0c0b000104030202040300" + "030304040a0b0c000105020200";

describe("the player's controls for Brawlback's Dolphin", () => {
  let dir: string;
  let ours: string;
  let theirs: string;
  const config = (name: string, text: string) => fs.promises.writeFile(path.join(ours, "Config", name), text);
  const their = (name: string) => fs.promises.readFile(path.join(theirs, "Config", name), "utf8");
  const picked = async (pad: number, at: number) => {
    const file = path.join(ours, "Online", "css-picks", `${pad}.ini`);
    await fs.promises.mkdir(path.dirname(file), { recursive: true });
    await fs.promises.writeFile(file, "[Pick]\n");
    await fs.promises.utimes(file, at, at);
  };

  beforeEach(async () => {
    dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "bb-controls-"));
    ours = path.join(dir, "ours");
    theirs = path.join(dir, "theirs");
    await fs.promises.mkdir(path.join(ours, "Config"), { recursive: true });
  });
  afterEach(async () => {
    await fs.promises.rm(dir, { recursive: true, force: true });
  });

  it("takes the controller of the last pick on our online CSS: the GameCube ports, then the Wii Remotes", async () => {
    expect(await lastPad(ours)).toBeNull();
    await picked(1, 1000);
    expect(await lastPad(ours)).toEqual({ kind: "gamecube", index: 0 });
    await picked(3, 2000);
    expect(await lastPad(ours)).toEqual({ kind: "gamecube", index: 2 });
    await picked(6, 3000);
    expect(await lastPad(ours)).toEqual({ kind: "wiimote", index: 1 });
    await picked(1, 4000);
    expect(await lastPad(ours)).toEqual({ kind: "gamecube", index: 0 });
  });

  it("with no setting at all, plays the adapter's port 1, as our Dolphin does", async () => {
    expect(await ourPad(ours)).toEqual({ kind: "gamecube", index: 0 });
    const carried = await carryOverControls(ours, theirs);
    // Every port is written: Brawlback's Dolphin has other defaults than ours (a standard controller on port 1).
    expect(carried.ini.Core).toEqual({
      SIDevice0: "12",
      SIDevice1: "0",
      SIDevice2: "0",
      SIDevice3: "0",
      AdapterRumble0: "True",
    });
    expect(carried.summary).toBe("GameCube port 1 (the adapter) as Brawlback's port 1");
  });

  it("makes the port the player plays ours on Brawlback's port 1, with its mapping", async () => {
    await config(
      "Dolphin.ini",
      "[Core]\nSIDevice0 = 12\nSIDevice1 = 6\nAdapterRumble1 = False\n[Input]\nBackgroundInput = True\n",
    );
    await config(
      "GCPadNew.ini",
      "[GCPad1]\nDevice = DInput/0/Keyboard Mouse\nButtons/A = X\n[GCPad2]\nDevice = XInput/0/Gamepad\nButtons/A = `Button A`\nMain Stick/Dead Zone = 12.0\n",
    );
    await picked(1, 1000);
    await picked(2, 2000);
    expect(await ourPad(ours)).toEqual({ kind: "gamecube", index: 1 });
    const carried = await carryOverControls(ours, theirs);
    expect(carried.ini.Core).toMatchObject({ SIDevice0: "6", SIDevice1: "0", AdapterRumble0: "False" });
    expect(carried.ini.Input).toEqual({ BackgroundInput: "True" });
    expect(carried.summary).toBe("GameCube port 2 (XInput/0/Gamepad) as Brawlback's port 1");
    const pads = await their("GCPadNew.ini");
    expect(readIniSection(pads, "GCPad1")).toEqual([
      "Device = XInput/0/Gamepad",
      "Buttons/A = `Button A`",
      "Main Stick/Dead Zone = 12.0",
    ]);
    // The rest of the file is ours as it is.
    expect(readIniSection(pads, "GCPad2")).toEqual(readIniSection(pads, "GCPad1"));
  });

  it("copies the mapping files unchanged when the player is on port 1, and leaves none of an earlier match", async () => {
    const pads = "[GCPad1]\r\nDevice = SDL/0/Xbox Series X Controller\r\nButtons/A = `Button S`\r\n";
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    await config("GCPadNew.ini", pads);
    await fs.promises.mkdir(path.join(theirs, "Config"), { recursive: true });
    await fs.promises.writeFile(path.join(theirs, "Config", "WiimoteNew.ini"), "[Wiimote1]\nSource = 1\n");
    await carryOverControls(ours, theirs);
    expect(await their("GCPadNew.ini")).toBe(pads);
    // Ours has no Wii Remote file: neither has theirs any more.
    await expect(their("WiimoteNew.ini")).rejects.toThrow();
  });

  it("a controller read through SDL: moved to evdev for Brawlback's Dolphin v1.0.2, which has no SDL (bug #502)", async () => {
    const sys = path.join(dir, "sys");
    const node = path.join(sys, "event11", "device");
    await fs.promises.mkdir(path.join(node, "capabilities"), { recursive: true });
    await fs.promises.mkdir(path.join(node, "id"), { recursive: true });
    await fs.promises.writeFile(path.join(node, "name"), "Microsoft Xbox Series S|X Controller\n");
    await fs.promises.writeFile(path.join(node, "id", "vendor"), "045e\n");
    await fs.promises.writeFile(path.join(node, "capabilities", "key"), "7cdb000000000000 0 8000000000 0 0\n");
    await fs.promises.writeFile(path.join(node, "capabilities", "abs"), "3003f\n");
    const pads =
      "[GCPad1]\nDevice = SDL/0/Xbox Series X Controller\nButtons/A = `Button S`\nMain Stick/Up = `Left Y+`\n" +
      "[GCPad2]\nDevice = XInput2/0/Virtual core pointer\n";
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    await config("GCPadNew.ini", pads);
    const linux = { platform: "linux" as const, sysInput: sys };

    const carried = await carryOverControls(ours, theirs, undefined, { release: "v1.0.2", ...linux });
    expect(readIniSection(await their("GCPadNew.ini"), "GCPad1")).toEqual([
      "Device = evdev/0/Microsoft Xbox Series S|X Controller",
      "Buttons/A = `SOUTH`",
      "Main Stick/Up = `Axis 1-`",
    ]);
    expect(readIniSection(await their("GCPadNew.ini"), "GCPad2")).toEqual(["Device = XInput2/0/Virtual core pointer"]);
    expect(carried.summary).toBe(
      "GameCube port 1 (evdev/0/Microsoft Xbox Series S|X Controller) as Brawlback's port 1 " +
        "(moved from SDL/0/Xbox Series X Controller: Brawlback's Dolphin has no SDL)",
    );

    // A release with SDL, or the adapter's port: as it is.
    await carryOverControls(ours, theirs, undefined, { release: "v1.0.3", ...linux });
    expect(await their("GCPadNew.ini")).toBe(pads);
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 12\n");
    await carryOverControls(ours, theirs, undefined, { release: "v1.0.2", ...linux });
    expect(await their("GCPadNew.ini")).toBe(pads);

    // No such pad to be found: as it is, and the log says so.
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    const lost = await carryOverControls(ours, theirs, undefined, {
      release: "v1.0.2",
      platform: "linux",
      sysInput: path.join(dir, "none"),
    });
    expect(await their("GCPadNew.ini")).toBe(pads);
    expect(lost.summary).toMatch(/has no SDL and this controller is not one it reads another way$/);
  });

  it("a port that is unplugged in the settings since: the first one that is set up", async () => {
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 6\nSIDevice3 = 0\n");
    await config("GCPadNew.ini", "[GCPad3]\nDevice = XInput/1/Gamepad\n");
    await picked(1, 1000);
    expect(await ourPad(ours)).toEqual({ kind: "gamecube", index: 2 });
    expect((await carryOverControls(ours, theirs)).ini.Core.SIDevice0).toBe("6");
    expect(readIniValue(await their("GCPadNew.ini"), "GCPad1", "Device")).toBe("XInput/1/Gamepad");
  });

  it("a Wii Remote player: their Wii Remote as Wii Remote 1, and the kind a match was made with decides", async () => {
    await config(
      "Dolphin.ini",
      "[Core]\nSIDevice0 = 0\nSIDevice1 = 0\nSIDevice2 = 0\nSIDevice3 = 0\nWiimoteContinuousScanning = True\n",
    );
    await config(
      "WiimoteNew.ini",
      "[Wiimote1]\nSource = 0\n[Wiimote2]\nSource = 1\nDevice = DInput/0/Keyboard Mouse\nExtension = Nunchuk\n",
    );
    // No pick yet: only a Wii Remote is set up, so that is the kind.
    expect(await ourPad(ours)).toEqual({ kind: "wiimote", index: 1 });
    await picked(6, 1000);
    const carried = await carryOverControls(ours, theirs);
    expect(carried.pad).toEqual({ kind: "wiimote", index: 1 });
    expect(carried.ini.Core).toMatchObject({ SIDevice0: "0", WiimoteContinuousScanning: "True" });
    expect(readIniSection(await their("WiimoteNew.ini"), "Wiimote1")).toEqual([
      "Source = 1",
      "Device = DInput/0/Keyboard Mouse",
      "Extension = Nunchuk",
    ]);
    expect(carried.summary).toBe("Wii Remote 2 (DInput/0/Keyboard Mouse) as Brawlback's Wii Remote 1");
    // The match was made as a GameCube one (the search began before the pick): a GameCube port it is.
    expect((await carryOverControls(ours, theirs, "gamecube")).pad).toEqual({ kind: "gamecube", index: 0 });
  });

  it("reads a name tag and its controls out of the Brawl save, as Brawlback carries them", () => {
    const save = saveWithTags([{ name: NOTAP }, { name: "ＮＴａｐ２", rumble: true, tapJump: true }]);
    expect(tagFromSave(save, NOTAP)).toEqual({ controller_tag: NOTAP, controller_profile: NOTAP_PROFILE });
    expect(tagFromSave(save, "ＮＴａｐ２")).toEqual({
      controller_tag: "ＮＴａｐ２",
      controller_profile: "01" + NOTAP_PROFILE.slice(2, 24) + "f0" + NOTAP_PROFILE.slice(26),
    });
    // 46 bytes: the rumble byte and the four layouts.
    expect(NOTAP_PROFILE).toHaveLength(92);
    expect(tagFromSave(save, "GONE")).toBeNull();
    expect(tagFromSave(save, "")).toBeNull();
    // Not a save of this layout.
    expect(tagFromSave(save.subarray(0, 4096), NOTAP)).toBeNull();
    // The last record of the save.
    expect(tagFromSave(saveWithTags([{ name: "Ｚ" }], 118), "Ｚ")?.controller_tag).toBe("Ｚ");
  });

  it("sends a layout only as Brawlback's Dolphin takes one (bug #426)", () => {
    // A real tag's layouts (Sarah's own save): GameCube flags 0x01, which Brawlback's Dolphin
    // refused the match for ("The matchmaking ticket contains an invalid controller profile").
    const real = Buffer.from(
      "0303040a0b0c000105020201" + "0100050903040204" + "0a0c0b000104030202040340" + "030304040a0b0c000105020280",
      "hex",
    );
    const save = saveWithTags([{ name: "ＳＡＲＡＨ", rumble: true }]);
    real.copy(save, 0x3dd8 + 0x14);
    // The same with the GameCube flags 0x00, and the rumble byte in front.
    const fixed = Buffer.from(real);
    fixed[11] = 0;
    expect(tagFromSave(save, "ＳＡＲＡＨ")?.controller_profile).toBe("01" + fixed.toString("hex"));
    // Each flag byte keeps only its own bits; an action past 0x0E ("none") is the default's.
    const odd = Buffer.from(real);
    odd[0] = 0x20;
    odd[11] = 0xff;
    odd[20] = 0x0f;
    odd[31] = 0xff;
    odd[44] = 0xf1;
    const sent = brawlbackLayout(odd);
    expect([0, 11, 20, 31, 44].map((i) => sent[i])).toEqual([0x03, 0xf0, 0x0a, 0xc3, 0x80]);
    // The rest as it was.
    expect([...sent].filter((_, i) => ![0, 11, 20, 31, 44].includes(i))).toEqual(
      [...real].filter((_, i) => ![0, 11, 20, 31, 44].includes(i)),
    );
  });

  it("sends the tag of the player's last lock-in, from the newer copy of the save; none without one", async () => {
    expect(await ourTag(ours)).toEqual(NO_TAG);
    const online = path.join(ours, "Online");
    await fs.promises.mkdir(online, { recursive: true });
    await fs.promises.writeFile(path.join(online, "last-tag.json"), JSON.stringify({ tag: NOTAP }));
    // A tag, and no save to read it from.
    expect(await ourTag(ours)).toEqual(NO_TAG);
    const save = path.join(ours, "Wii", "title", "00010000", "52534245", "data");
    await fs.promises.mkdir(save, { recursive: true });
    await fs.promises.writeFile(path.join(save, "autosv0.bin"), saveWithTags([{ name: NOTAP, tapJump: true }]));
    await fs.promises.utimes(path.join(save, "autosv0.bin"), 1000, 1000);
    await fs.promises.writeFile(path.join(save, "autosv1.bin"), saveWithTags([{ name: NOTAP }]));
    await fs.promises.utimes(path.join(save, "autosv1.bin"), 2000, 2000);
    expect(await ourTag(ours)).toEqual({ controller_tag: NOTAP, controller_profile: NOTAP_PROFILE });
    // The player plays without a tag now.
    await fs.promises.writeFile(path.join(online, "last-tag.json"), JSON.stringify({ tag: "" }));
    expect(await ourTag(ours)).toEqual(NO_TAG);
    // A NAND elsewhere (Dolphin's NANDRootPath).
    await fs.promises.writeFile(path.join(online, "last-tag.json"), JSON.stringify({ tag: "ＡＢ" }));
    const elsewhere = path.join(dir, "nand", "title", "00010000", "52534245", "data");
    await fs.promises.mkdir(elsewhere, { recursive: true });
    await fs.promises.writeFile(path.join(elsewhere, "autosv0.bin"), saveWithTags([{ name: "ＡＢ" }]));
    await config("Dolphin.ini", `[General]\nNANDRootPath = ${path.join(dir, "nand")}\n`);
    expect((await ourTag(ours)).controller_tag).toBe("ＡＢ");
  });

  it("a Switch Pro Controller through SDL on Windows: our game closes by itself first (bug #508)", async () => {
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    await config("GCPadNew.ini", "[GCPad1]\nDevice = SDL/0/Nintendo Switch Pro Controller\nButtons/A = `Button E`\n");
    expect(await padNeedsOurGameToLetGo(ours, "gamecube", "v1.0.2", "win32")).toBe(true);
    const carried = await carryOverControls(ours, theirs, "gamecube", { release: "v1.0.2", platform: "win32" });
    expect(readIniSection(await their("GCPadNew.ini"), "GCPad1")).toEqual([
      "Device = DInput/0/Wireless Gamepad",
      "Buttons/A = `Button 1`",
    ]);
    expect(carried.summary).toBe(
      "GameCube port 1 (DInput/0/Wireless Gamepad) as Brawlback's port 1 " +
        "(moved from SDL/0/Nintendo Switch Pro Controller: Brawlback's Dolphin has no SDL)",
    );
    // A release with SDL, another OS, another pad, the adapter: ended as before when it is slow.
    expect(await padNeedsOurGameToLetGo(ours, "gamecube", "v1.0.3", "win32")).toBe(false);
    expect(await padNeedsOurGameToLetGo(ours, "gamecube", "v1.0.2", "linux")).toBe(false);
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 12\n");
    expect(await padNeedsOurGameToLetGo(ours, "gamecube", "v1.0.2", "win32")).toBe(false);
    await config("Dolphin.ini", "[Core]\nSIDevice0 = 6\n");
    await config("GCPadNew.ini", "[GCPad1]\nDevice = SDL/0/Xbox One Controller\n");
    expect(await padNeedsOurGameToLetGo(ours, "gamecube", "v1.0.2", "win32")).toBe(false);
    // An emulated Wii Remote on it.
    await config("WiimoteNew.ini", "[Wiimote1]\nSource = 1\nDevice = SDL/0/Nintendo Switch Pro Controller\n");
    expect(await padNeedsOurGameToLetGo(ours, "wiimote", "v1.0.2", "win32")).toBe(true);
  });
});

describe("a whole section of an ini", () => {
  it("is read, replaced, added and taken out, the rest kept", () => {
    const ini = "[A]\r\nx = 1\r\n\r\n[B]\r\ny = 2\r\nz = 3\r\n[C]\r\nw = 4\r\n";
    expect(readIniSection(ini, "b")).toEqual(["y = 2", "z = 3"]);
    expect(readIniSection(ini, "D")).toBeNull();
    expect(setIniSection(ini, "A", ["y = 2"])).toBe("[B]\r\ny = 2\r\nz = 3\r\n[C]\r\nw = 4\r\n[A]\r\ny = 2\r\n");
    expect(setIniSection("", "A", ["x = 1"])).toBe("[A]\nx = 1\n");
    expect(setIniSection("[A]\nx = 1\n", "A", null)).toBe("");
  });
});
