// The player's own controls in Brawlback's Dolphin: the same controller, the same mapping and the
// same name tag as in our game (docs/design/brawlback-crossplay.md §11).
//
// Our game plays whichever controller the player presses with; Brawlback's Dolphin reads port 1 and
// nothing else (tried: a controller on port 2 alone moves nothing). And our Dolphin takes a port
// with no setting for the GameCube controller adapter, where Dolphin's own default is a standard
// controller on port 1 and nothing on the others. So nothing is left to either Dolphin's defaults:
// the controller the player last picked a character with on our online CSS becomes Brawlback's
// port 1 (or its Wii Remote 1), with its device and its mapping, before each match.
//
// The in-game controls (tap jump, the buttons' actions) are the name tag's, as in our game: the
// tag of the player's last lock-in travels with the search as Brawlback's "controller tag".

import fs from "fs";
import path from "path";

import { BRAWL_SAVE_DIR, nandRootFor } from "../install/brawl_save";
import { defaultControllerKind, readDolphinControllers } from "../mods/controllers";
import { readIniSection, readIniValue, setIniSection } from "./ini_text";
import type { BrawlbackControllerType } from "./protocol";
import { brawlbackReadsSdl, isSwitchPro, moveSdlDevice, moveSectionLines, parseSdlDevice } from "./sdl_mapping";

/** A controller of our Dolphin's Controllers settings: GameCube port or Wii Remote `index` + 1. */
export type OurPad = { kind: BrawlbackControllerType; index: number };

/** Brawlback's "controller tag": a name tag and its controls, or two empty strings for none. */
export type ControllerTag = { controller_tag: string; controller_profile: string };

export const NO_TAG: ControllerTag = { controller_tag: "", controller_profile: "" };

/** Our Dolphin's default for a GameCube port with no setting (MainSettings.cpp): the adapter. */
const OUR_SI_DEFAULT = "12";
const SI_NONE = "0";
const SI_STANDARD = "6";
const SI_ADAPTER = "12";

const readText = (file: string) => fs.promises.readFile(file, "utf8").catch(() => "");

/**
 * The controller the player last picked a character with on our online CSS: our Dolphin keeps each
 * controller's pick in `Online/css-picks/<n>.ini` (1-4 the GameCube ports, 5-8 the Wii Remotes), so
 * the file written last names it. Null before the first pick.
 */
export async function lastPad(ourUser: string): Promise<OurPad | null> {
  const folder = path.join(ourUser, "Online", "css-picks");
  let newest: { pad: number; mtimeMs: number } | null = null;
  for (let pad = 1; pad <= 8; pad++) {
    const stat = await fs.promises.stat(path.join(folder, `${pad}.ini`)).catch(() => null);
    if (stat && (!newest || stat.mtimeMs > newest.mtimeMs)) {
      newest = { pad, mtimeMs: stat.mtimeMs };
    }
  }
  if (!newest) {
    return null;
  }
  return newest.pad <= 4 ? { kind: "gamecube", index: newest.pad - 1 } : { kind: "wiimote", index: newest.pad - 5 };
}

/**
 * The controller to play a Brawlback match with: the last one played online when it is still set
 * up (and of the `kind` the match was made with), else the first of its kind set up, else port 1.
 */
export async function ourPad(ourUser: string, kind?: BrawlbackControllerType): Promise<OurPad> {
  const last = await lastPad(ourUser);
  const setUp = await readDolphinControllers(ourUser);
  const wanted = kind ?? last?.kind ?? (defaultControllerKind(setUp) === "wiimote" ? "wiimote" : "gamecube");
  const ofKind = wanted === "gamecube" ? setUp.gc : setUp.wiimote;
  if (last && last.kind === wanted && ofKind.some((controller) => controller.index === last.index + 1)) {
    return last;
  }
  return { kind: wanted, index: (ofKind[0]?.index ?? 1) - 1 };
}

// ---- the name tag ----

/** Brawl NTSC-U's autosv0.bin (P+'s too): its size, and where its name tags are. */
const SAVE_SIZE = 0xc680;
const TAGS_AT = 0x3dd8;
const TAG_SIZE = 0x124;
const TAG_COUNT = 120;
const TAG_CHARS = 5;
const TAG_RUMBLE = 0x0c;
/** The GameCube (12), Wii Remote (8), Nunchuk (12) and Classic Controller (13) layouts. */
const TAG_LAYOUTS = 0x14;
const TAG_LAYOUTS_SIZE = 45;

/**
 * What Brawlback takes for a tag's name: Brawl's own name keyboard and the narrow letters its
 * Dolphin widens (its client's normalizeBrawlTag).
 */
const TAG_REPERTOIRE = new Set(
  Array.from(
    "　＠（）＾：；ＡＢＣＤＥＦＧＨＩＪＫＬＭＮＯＰＱＲＳＴＵＶＷＸＹＺ" +
      "ａｂｃｄｅｆｇｈｉｊｋｌｍｎｏｐｑｒｓｔｕｖｗｘｙｚ！？＆％＄・，．／～" +
      "１２３４５６７８９－＋×＝０" +
      "ÀÁÂÄàáâäÇçÈÉÊËèéêëÌÍÎÏìíîïÒÓÔÖŒòóôöœÑñßÞþÙÚÛÜùúûü" +
      "¡¿￡€＿′°＃↑↓→←" +
      "あいうえおぁぃぅぇぉかきくけこさしすせそたちつてとっなにぬねのはひふへほ" +
      "まみむめもやゆよゃゅょらりるれろわをんゎー、。" +
      "がぎぐげござじずぜぞだぢづでどばびぶべぼぱぴぷぺぽ" +
      "アイウエオァィゥェォカキクケコサシスセソタチツテトッナニヌネノハヒフヘホ" +
      "マミムメモヤユヨャュョラリルレロワヲンヮ" +
      "ガギグゲゴザジズゼゾダヂヅデドバビブベボパピプペポヴ" +
      " !#$%&'()+,-./0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ^_abcdefghijklmnopqrstuvwxyz~·£",
  ),
);

/** Brawl's default layout (Brawlback's client: BRAWL_DEFAULT_LAYOUT). */
const DEFAULT_LAYOUT = [
  0x03, 0x03, 0x04, 0x0a, 0x0b, 0x0c, 0x00, 0x01, 0x05, 0x02, 0x02, 0x80, 0x01, 0x00, 0x05, 0x09, 0x03, 0x04, 0x02,
  0x04, 0x0a, 0x0c, 0x0b, 0x00, 0x01, 0x04, 0x03, 0x02, 0x02, 0x04, 0x03, 0x40, 0x03, 0x03, 0x04, 0x04, 0x0a, 0x0b,
  0x0c, 0x00, 0x01, 0x05, 0x02, 0x02, 0x80,
];

/**
 * The bits each flag byte of a layout may have in Brawlback's Dolphin (its profile check in
 * Dolphin.exe v1.0.0, RVA 0x397890): GameCube 0xF0 (tap jump 0x80, P+'s "controls set" 0x70),
 * Nunchuk 0xC3, Classic Controller 0x80. Every other byte is an action, at most 0x0E ("none").
 */
const LAYOUT_FLAG_BITS: Record<number, number> = { 11: 0xf0, 31: 0xc3, 44: 0x80 };

/**
 * A save's layout as Brawlback's Dolphin takes one. Real tags have other bits in the flag bytes
 * (bug #426: GameCube flags 0x01, in Sarah's own tags too), and Brawlback's Dolphin refuses the
 * whole match for one ("The matchmaking ticket contains an invalid controller profile"). The game
 * reads none of those bits, and our game drops them too when it applies a tag (online_match.cpp
 * layoutByte, an action out of range = the default's): the controls stay the player's.
 */
export function brawlbackLayout(layout: Uint8Array): Buffer {
  return Buffer.from(
    Array.from(layout, (value, i) => {
      const flags = LAYOUT_FLAG_BITS[i];
      if (flags !== undefined) {
        return value & flags;
      }
      return value <= 0x0e ? value : DEFAULT_LAYOUT[i];
    }),
  );
}

/** A tag's name as the save has it (UTF-16, big-endian, up to five characters). */
function tagName(save: Buffer, at: number): string {
  let name = "";
  for (let i = 0; i < TAG_CHARS; i++) {
    const unit = save.readUInt16BE(at + i * 2);
    if (unit === 0) {
      break;
    }
    name += String.fromCharCode(unit);
  }
  return name;
}

/**
 * The tag of that name in a Brawl save's autosv0.bin as Brawlback carries one: the name, and its
 * rumble byte and four controller layouts in hex (Brawlback's client: controllerTagSessionFields).
 * Null when the save has no such tag, or is no save of this layout.
 */
export function tagFromSave(save: Buffer, name: string): ControllerTag | null {
  if (save.length !== SAVE_SIZE || name === "") {
    return null;
  }
  for (let i = 0; i < TAG_COUNT; i++) {
    const at = TAGS_AT + i * TAG_SIZE;
    if (at + TAG_LAYOUTS + TAG_LAYOUTS_SIZE > save.length) {
      break;
    }
    if (tagName(save, at) !== name) {
      continue;
    }
    const sent = Array.from(name)
      .filter((character) => TAG_REPERTOIRE.has(character))
      .join("");
    if (sent === "") {
      return null;
    }
    const profile = Buffer.concat([
      Buffer.from([save[at + TAG_RUMBLE] ? 1 : 0]),
      brawlbackLayout(save.subarray(at + TAG_LAYOUTS, at + TAG_LAYOUTS + TAG_LAYOUTS_SIZE)),
    ]);
    return { controller_tag: sent, controller_profile: profile.toString("hex") };
  }
  return null;
}

/**
 * The name tag the player last locked in with in our game (our Dolphin keeps its name in
 * `Online/last-tag.json`), with its controls from the Brawl save of the netplay NAND. None when the
 * player plays without a tag.
 */
export async function ourTag(ourUser: string): Promise<ControllerTag> {
  let name = "";
  try {
    const kept = JSON.parse(await fs.promises.readFile(path.join(ourUser, "Online", "last-tag.json"), "utf8")) as {
      tag?: unknown;
    };
    name = typeof kept.tag === "string" ? kept.tag : "";
  } catch {
    // No tag was ever picked.
  }
  if (name === "") {
    return NO_TAG;
  }
  const dolphin = await readText(path.join(ourUser, "Config", "Dolphin.ini"));
  const save = path.join(
    nandRootFor(ourUser, readIniValue(dolphin, "General", "NANDRootPath") ?? undefined),
    ...BRAWL_SAVE_DIR,
  );
  // The game writes its two copies in turn: the newer one first.
  const copies: { file: string; mtimeMs: number }[] = [];
  for (const file of ["autosv0.bin", "autosv1.bin"]) {
    const stat = await fs.promises.stat(path.join(save, file)).catch(() => null);
    if (stat) {
      copies.push({ file: path.join(save, file), mtimeMs: stat.mtimeMs });
    }
  }
  copies.sort((a, b) => b.mtimeMs - a.mtimeMs);
  for (const copy of copies) {
    const tag = tagFromSave(await fs.promises.readFile(copy.file), name);
    if (tag) {
      return tag;
    }
  }
  return NO_TAG;
}

// ---- the controller and its mapping ----

export type CarriedControls = {
  pad: OurPad;
  /** `[Section] Key = value` for Brawlback's Dolphin.ini. */
  ini: Record<string, Record<string, string>>;
  /** One line for the log. */
  summary: string;
};

/** Where Brawlback's Dolphin is, for what it can read (sdl_mapping.ts). */
export type CarryOptions = {
  /** The installed Brawlback release (its tag). */
  release?: string;
  /** Tests: another system, and a stand-in for /sys/class/input. */
  platform?: NodeJS.Platform;
  sysInput?: string;
};

/**
 * Copies the player's controller set-up from our Dolphin's User folder into Brawlback's: the
 * mapping files, and the player's controller (`ourPad`) as port 1 or Wii Remote 1. Returns what its
 * Dolphin.ini gets; every port is written, set here or not. A controller our Dolphin reads through
 * SDL moves to a backend Brawlback's Dolphin has when it has no SDL (bug #502, sdl_mapping.ts).
 */
export async function carryOverControls(
  ourUser: string,
  theirUser: string,
  kind?: BrawlbackControllerType,
  opts: CarryOptions = {},
): Promise<CarriedControls> {
  const ourConfig = path.join(ourUser, "Config");
  const theirConfig = path.join(theirUser, "Config");
  await fs.promises.mkdir(theirConfig, { recursive: true });
  const pad = await ourPad(ourUser, kind);
  const dolphin = await readText(path.join(ourConfig, "Dolphin.ini"));

  const put = async (name: string, contents: string) => {
    if (contents === "") {
      // Ours has none: Dolphin's own defaults there too, not what an earlier match left.
      await fs.promises.rm(path.join(theirConfig, name), { force: true });
    } else {
      await fs.promises.writeFile(path.join(theirConfig, name), contents);
    }
  };
  let gcPads = await readText(path.join(ourConfig, "GCPadNew.ini"));
  if (pad.kind === "gamecube" && pad.index > 0) {
    gcPads = setIniSection(gcPads, "GCPad1", readIniSection(gcPads, `GCPad${pad.index + 1}`));
  }
  let wiimotes = await readText(path.join(ourConfig, "WiimoteNew.ini"));
  if (pad.kind === "wiimote" && pad.index > 0) {
    wiimotes = setIniSection(wiimotes, "Wiimote1", readIniSection(wiimotes, `Wiimote${pad.index + 1}`));
  }

  // The player's controller read through SDL, where Brawlback's Dolphin has none: a standard
  // controller's port 1 or an emulated Wii Remote 1 (the adapter and real Wii Remotes map nothing).
  let sdlNote = "";
  const mapped =
    pad.kind === "gamecube"
      ? (readIniValue(dolphin, "Core", `SIDevice${pad.index}`) ?? OUR_SI_DEFAULT) === SI_STANDARD
      : readIniValue(wiimotes, "Wiimote1", "Source") !== "2";
  if (mapped && !brawlbackReadsSdl(opts.release)) {
    const section = pad.kind === "gamecube" ? "GCPad1" : "Wiimote1";
    const file = pad.kind === "gamecube" ? gcPads : wiimotes;
    const device = readIniValue(file, section, "Device") ?? "";
    if (device.startsWith("SDL/")) {
      const moved = await moveSdlDevice(device, opts);
      if (moved) {
        const lines = moveSectionLines(readIniSection(file, section) ?? [], device, moved);
        if (pad.kind === "gamecube") {
          gcPads = setIniSection(gcPads, section, lines);
        } else {
          wiimotes = setIniSection(wiimotes, section, lines);
        }
        sdlNote = ` (moved from ${device}: Brawlback's Dolphin has no SDL)`;
      } else {
        sdlNote = `: Brawlback's Dolphin has no SDL and this controller is not one it reads another way`;
      }
    }
  }
  await put("GCPadNew.ini", gcPads);
  await put("WiimoteNew.ini", wiimotes);

  // The GameCube port that becomes port 1: the player's, or our port 1 beside a Wii Remote.
  const port = pad.kind === "gamecube" ? pad.index : 0;
  const si = readIniValue(dolphin, "Core", `SIDevice${port}`) ?? OUR_SI_DEFAULT;
  const ini: Record<string, Record<string, string>> = {
    Core: {
      SIDevice0: si,
      SIDevice1: SI_NONE,
      SIDevice2: SI_NONE,
      SIDevice3: SI_NONE,
      AdapterRumble0: readIniValue(dolphin, "Core", `AdapterRumble${port}`) ?? "True",
    },
  };
  // What else of Dolphin.ini reaches a controller, where ours has it set.
  const also: [string, string][] = [
    ["Core", "WiimoteContinuousScanning"],
    ["Core", "WiimoteEnableSpeaker"],
    ["Core", "WiimoteControllerInterface"],
    ["Input", "BackgroundInput"],
    ["BluetoothPassthrough", "Enabled"],
    ["BluetoothPassthrough", "VID"],
    ["BluetoothPassthrough", "PID"],
    ["BluetoothPassthrough", "LinkKeys"],
  ];
  for (const [section, key] of also) {
    const value = readIniValue(dolphin, section, key);
    if (value !== null) {
      ini[section] = { ...ini[section], [key]: value };
    }
  }

  let summary: string;
  if (pad.kind === "wiimote") {
    const source = readIniValue(wiimotes, "Wiimote1", "Source");
    const device = source === "2" ? "a real one" : readIniValue(wiimotes, "Wiimote1", "Device") ?? "no device";
    summary = `Wii Remote ${pad.index + 1} (${device}) as Brawlback's Wii Remote 1`;
  } else if (si === SI_ADAPTER) {
    summary =
      `GameCube port ${port + 1} (the adapter) as Brawlback's port 1` +
      (port > 0 ? `: its Dolphin reads the adapter's port 1 only, the controller has to be plugged in there` : "");
  } else if (si === SI_STANDARD) {
    summary = `GameCube port ${port + 1} (${
      readIniValue(gcPads, "GCPad1", "Device") ?? "no device"
    }) as Brawlback's port 1`;
  } else {
    summary = `GameCube port ${port + 1} has no controller (SIDevice ${si})`;
  }
  return { pad, ini, summary: summary + sdlNote };
}

/**
 * Whether our game has to be let close by itself, not ended, for the player's controller to work in
 * Brawlback's Dolphin: a Switch Pro Controller our Dolphin reads through SDL, where Brawlback's
 * Dolphin has no SDL and reads it through DirectInput (bug report #508). SDL switches the pad to its
 * full reports, and back to the simple ones Windows reads only when it lets the pad go; a Dolphin
 * that is ended keeps the pad on full reports, and DirectInput reads nothing from it until it is
 * paired again.
 */
export async function padNeedsOurGameToLetGo(
  ourUser: string,
  kind: BrawlbackControllerType | undefined,
  release: string | undefined,
  platform: NodeJS.Platform = process.platform,
): Promise<boolean> {
  if (platform !== "win32" || brawlbackReadsSdl(release)) {
    return false;
  }
  const pad = await ourPad(ourUser, kind);
  const config = path.join(ourUser, "Config");
  let device: string | null;
  if (pad.kind === "gamecube") {
    const dolphin = await readText(path.join(config, "Dolphin.ini"));
    if ((readIniValue(dolphin, "Core", `SIDevice${pad.index}`) ?? OUR_SI_DEFAULT) !== SI_STANDARD) {
      return false;
    }
    device = readIniValue(await readText(path.join(config, "GCPadNew.ini")), `GCPad${pad.index + 1}`, "Device");
  } else {
    const wiimotes = await readText(path.join(config, "WiimoteNew.ini"));
    const section = `Wiimote${pad.index + 1}`;
    device = readIniValue(wiimotes, section, "Source") === "2" ? null : readIniValue(wiimotes, section, "Device");
  }
  const sdl = parseSdlDevice(device ?? "");
  return sdl !== null && isSwitchPro(sdl.name);
}

/**
 * Whether Brawlback's Dolphin may only start once our game is gone: when the player's controller is
 * one that a single program holds at a time. The GameCube adapter is (both Dolphins find it by USB
 * hotplug, and one that finds it taken does not look again), and so is a real Wii Remote. A
 * controller Dolphin reads through XInput, SDL or DirectInput, or the keyboard, is shared: then
 * Brawlback's Dolphin starts while ours is still closing (docs/design/brawlback-crossplay.md §12).
 */
export async function controllerIsHeldByOurGame(ourUser: string, kind?: BrawlbackControllerType): Promise<boolean> {
  const pad = await ourPad(ourUser, kind);
  const config = path.join(ourUser, "Config");
  const dolphin = await readText(path.join(config, "Dolphin.ini"));
  if (pad.kind === "gamecube") {
    return (readIniValue(dolphin, "Core", `SIDevice${pad.index}`) ?? OUR_SI_DEFAULT) === SI_ADAPTER;
  }
  if ((readIniValue(dolphin, "BluetoothPassthrough", "Enabled") ?? "").toLowerCase() === "true") {
    return true;
  }
  const wiimotes = await readText(path.join(config, "WiimoteNew.ini"));
  return readIniValue(wiimotes, `Wiimote${pad.index + 1}`, "Source") === "2";
}
