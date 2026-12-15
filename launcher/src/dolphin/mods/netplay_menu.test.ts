import { Fat32Volume } from "@brawl_assets/fat32_writer";
import { makeEmptyFat32Image } from "@brawl_assets/testing/fat_image";
import fs from "fs";
import os from "os";
import path from "path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";

import { activationAsOffline, addonTable, codeMenuEntries, lineMap, netplayMenuFix, remapIndex } from "./netplay_menu";

const BASE = 0x804e0000;

/**
 * A Code Menu file: the header (its +4 the main page), one page, the lines of the given texts and
 * sizes, then (`table`) the add-on table: the addresses of the named lines, at `tableAt` (or right
 * after the lines).
 */
function menu(
  lines: [string, number][],
  table: string[] = [],
  tableAt?: number,
): { file: Buffer; at: Record<string, number>; tableAt: number } {
  const parts: Buffer[] = [];
  const header = Buffer.alloc(0x40);
  header.writeUInt32BE(BASE + 0x40, 0);
  header.writeUInt32BE(BASE + 0x40, 4);
  parts.push(header, Buffer.alloc(0x14)); // the page: its +0 the current line's offset (0 here)
  const at: Record<string, number> = {};
  let offset = 0x40 + 0x14;
  for (const [text, size] of lines) {
    const line = Buffer.alloc(size);
    line.writeUInt16BE(size, 0);
    line[2] = 0;
    line.writeUInt16BE(0x20, 5);
    line.write(`${text}:  %s`, 0x20, "latin1");
    parts.push(line);
    at[text] = offset;
    offset += size;
  }
  const start = tableAt ?? offset + 0xc;
  const out = Buffer.alloc(start + 4 * table.length + 0xc);
  Buffer.concat(parts).copy(out);
  table.forEach((t, i) => out.writeUInt32BE(BASE + at[t], start + 4 * i));
  return { file: out, at, tableAt: start };
}

function index(pointers: number[]): Buffer {
  const out = Buffer.alloc(4 + pointers.length * 4);
  out.writeUInt32BE(0xffffffff, 0);
  pointers.forEach((p, i) => out.writeUInt32BE(BASE + p, 4 + i * 4));
  return out;
}

const ADDONS = ["Volume Ratio", "Raycast Display"];
// Cobalt's case: dnet.cmnu another build of the menu, its lines elsewhere and shorter.
const data = menu(
  [
    ["Raycast Display", 0x40],
    ["Volume Ratio", 0x40],
    ["Parries", 0x40],
    ["Hitfalling", 0x40],
    ["Tilt Cancels", 0x40],
  ],
  ADDONS,
  0x200,
);
const dnet = menu(
  [
    ["Volume Ratio", 0x40],
    ["Raycast Display", 0x40],
    ["Parries", 0x3c],
    ["Hitfalling", 0x3c],
    ["Tilt Cancels", 0x3c],
  ],
  ADDONS,
);
const hub = index([data.at["Parries"], data.at["Hitfalling"]]);

describe("the Code Menu's lines", () => {
  it("walks a menu's lines and finds its add-on table", () => {
    const entries = codeMenuEntries(data.file);
    expect([...entries.at.keys()]).toEqual(Object.values(data.at));
    expect(entries.at.get(data.at["Hitfalling"])).toBe("Hitfalling:  %s");
    expect(addonTable(data.file, entries)).toEqual({
      at: 0x200,
      lines: [data.at["Volume Ratio"], data.at["Raycast Display"]],
    });
  });

  it("points an index built for data.cmnu at dnet.cmnu's same lines", () => {
    const d = codeMenuEntries(data.file);
    const map = lineMap(d, codeMenuEntries(dnet.file));
    const fixed = remapIndex(hub, d, map)!;
    expect(fixed.readUInt32BE(0)).toBe(0xffffffff);
    expect(fixed.readUInt32BE(4)).toBe(BASE + dnet.at["Parries"]);
    expect(fixed.readUInt32BE(8)).toBe(BASE + dnet.at["Hitfalling"]);
    // The same layout (vBrawl, PM Reload): nothing to change.
    expect(remapIndex(hub, d, lineMap(d, codeMenuEntries(data.file)))).toBeNull();
    // An index that is not data.cmnu's: left alone.
    expect(remapIndex(index([data.at["Parries"] + 4]), d, map)).toBeNull();
  });
});

/** `m` with the line `text`'s value (+8) and default (+0x10) set. */
function withValue(m: ReturnType<typeof menu>, text: string, value: number): Buffer {
  const out = Buffer.from(m.file);
  out.writeUInt32BE(value, m.at[text] + 8);
  out.writeUInt32BE(value, m.at[text] + 0x10);
  return out;
}

// vBrawl's and Combo Mode's: the netplay menu's Code Menu Activation OFF (2), the offline one's Default (0).
const offlineMenu = menu([
  ["Autoskip Results Screen", 0x3c],
  ["Code Menu Activation", 0x58],
  ["Debug Mode", 0x2c],
]);
const netplayOff = withValue(offlineMenu, "Code Menu Activation", 2);
netplayOff.writeUInt32BE(1, offlineMenu.at["Autoskip Results Screen"] + 8);
netplayOff.writeUInt32BE(1, offlineMenu.at["Autoskip Results Screen"] + 0x10);

describe("the netplay Code Menu's activation", () => {
  it("takes the offline menu's activation, value and default, and nothing else (#705)", () => {
    const fixed = activationAsOffline(netplayOff, offlineMenu.file)!;
    const line = offlineMenu.at["Code Menu Activation"];
    expect(fixed.readUInt32BE(line + 8)).toBe(0);
    expect(fixed.readUInt32BE(line + 0x10)).toBe(0);
    // Autoskip Results Screen keys the session by its default: still the netplay menu's.
    expect(fixed.readUInt32BE(offlineMenu.at["Autoskip Results Screen"] + 0x10)).toBe(1);
    const differ = [...fixed.keys()].filter((i) => fixed[i] !== netplayOff[i]);
    expect(differ).toEqual([line + 11, line + 0x13]);
  });

  it("leaves a menu alone that has it already, or has no such line", () => {
    expect(activationAsOffline(offlineMenu.file, offlineMenu.file)).toBeNull();
    expect(activationAsOffline(withValue(offlineMenu, "Code Menu Activation", 1), netplayOff)).not.toBeNull();
    expect(activationAsOffline(data.file, dnet.file)).toBeNull();
    expect(activationAsOffline(netplayOff, data.file)).toBeNull();
  });
});

describe("netplayMenuFix", () => {
  let root: string;
  let n = 0;

  beforeAll(async () => {
    root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "netplay-menu-"));
  });

  afterAll(async () => {
    await fs.promises.rm(root, { recursive: true, force: true });
  });

  async function card(files: Record<string, Buffer>): Promise<string> {
    const image = path.join(root, `card-${n++}.raw`);
    await makeEmptyFat32Image(image);
    const vol = await Fat32Volume.open(image, { writable: true });
    for (const [p, d] of Object.entries(files)) {
      await vol.writeFile(p, d);
    }
    await vol.flush();
    await vol.close();
    return image;
  }

  it("points a card's add-ons built for data.cmnu at dnet.cmnu's lines", async () => {
    const image = await card({
      "/Cobalt/pf/menu3/data.cmnu": data.file,
      "/Cobalt/pf/menu3/dnet.cmnu": dnet.file,
      "/Cobalt/Source/CM_Addons/MECH_HUB/idx.dat": hub,
      "/Cobalt/Source/CM_Addons/VOLBLNCE/Source.asm": Buffer.from("no index"),
    });
    const logs: string[] = [];
    const fix = await netplayMenuFix(image, "Cobalt", (m) => logs.push(m));
    expect(fix.map((f) => f.sdPath)).toEqual([
      "/Cobalt/Source/CM_Addons/MECH_HUB/idx.dat",
      "/Cobalt/pf/menu3/dnet.cmnu",
    ]);
    const [idx, menuFile] = fix.map((f) => f.data);
    expect(idx.readUInt32BE(8)).toBe(BASE + dnet.at["Hitfalling"]);
    // dnet.cmnu's lines as they were; data.cmnu's add-on slots hold dnet.cmnu's lines.
    const linesEnd = codeMenuEntries(dnet.file).end;
    expect(menuFile.subarray(0, linesEnd).equals(dnet.file.subarray(0, linesEnd))).toBe(true);
    expect(menuFile.readUInt32BE(data.tableAt)).toBe(BASE + dnet.at["Volume Ratio"]);
    expect(menuFile.readUInt32BE(data.tableAt + 4)).toBe(BASE + dnet.at["Raycast Display"]);
    expect(logs.join("\n")).toContain("built for data.cmnu");
  });

  it("leaves a card alone whose netplay menu fits its add-ons, or that has none", async () => {
    // vBrawl's: the same lines, another default (its Autoskip Results Screen ON).
    const sameLayout = Buffer.from(data.file);
    sameLayout[data.at["Parries"] + 0x13] = 1;
    const same = await card({
      "/vBrawl/pf/menu3/data.cmnu": data.file,
      "/vBrawl/pf/menu3/dnet.cmnu": sameLayout,
      "/vBrawl/Source/CM_Addons/MECH_HUB/idx.dat": hub,
    });
    expect(await netplayMenuFix(same, "vBrawl")).toEqual([]);
    const noIndex = await card({
      "/Project+/pf/menu3/data.cmnu": data.file,
      "/Project+/pf/menu3/dnet.cmnu": dnet.file,
    });
    expect(await netplayMenuFix(noIndex, "Project+")).toEqual([]);
    expect(await netplayMenuFix(noIndex, "Cobalt")).toEqual([]);
    expect(await netplayMenuFix(path.join(root, "missing.raw"), "Cobalt")).toEqual([]);
  });

  it("gives a netplay menu with its activation off the offline menu's, online and played alone (#705)", async () => {
    const image = await card({
      "/ComboMode+/rsbe/pf/menu3/data.cmnu": offlineMenu.file,
      "/ComboMode+/rsbe/pf/menu3/dnet.cmnu": netplayOff,
      "/ComboMode+/Source/CM_Addons/RAYDEBUG/Source.asm": Buffer.from("no index"),
    });
    const logs: string[] = [];
    for (const alone of [false, true]) {
      const fix = await netplayMenuFix(image, "ComboMode+/rsbe", (m) => logs.push(m), alone);
      expect(fix.map((f) => f.sdPath)).toEqual(["/ComboMode+/rsbe/pf/menu3/dnet.cmnu"]);
      expect(fix[0].data.equals(activationAsOffline(netplayOff, offlineMenu.file)!)).toBe(true);
    }
    expect(logs.join("\n")).toContain("activation off");
  });

  it("played alone, leaves a card's add-ons as they are", async () => {
    const image = await card({
      "/Cobalt/pf/menu3/data.cmnu": data.file,
      "/Cobalt/pf/menu3/dnet.cmnu": dnet.file,
      "/Cobalt/Source/CM_Addons/MECH_HUB/idx.dat": hub,
    });
    expect(await netplayMenuFix(image, "Cobalt", undefined, true)).toEqual([]);
  });
});
