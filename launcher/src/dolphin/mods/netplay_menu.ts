// SPDX-License-Identifier: GPL-3.0-or-later

import { FatImage } from "@brawl_assets/fat32";

import { codeFolders } from "./plus_family";

/**
 * A mod's Code Menu is a file the game loads to 0x804E0000: `pf/menu3/data.cmnu` when it boots
 * offline, `pf/menu3/dnet.cmnu` when it boots for netplay (P+'s Netplay Launcher and `NETPLAY.GCT`),
 * as every online game and the plugin's own offline play do. Code Menu Builder add-ons find their
 * lines through addresses fixed when the menu was built: the add-on's index
 * (`Source/CM_Addons/<addon>/idx.dat`, one line address each, which a plugin reads: Cobalt's
 * lavaGameTweaks.rel for its Mechanics Hub) and the menu's own table of add-on line addresses at its
 * end (`AddonAliases.asm`: the codesets read a line's address from a slot of it).
 *
 * Cobalt X builds both from data.cmnu, and its dnet.cmnu has its lines elsewhere (another build of the
 * menu: Volume Ratio and Raycast Display swapped, the gameplay modifiers 0x58 bytes earlier, its table
 * 0x64 bytes earlier, the file 0x70 bytes shorter), while `NETPLAY.GCT`'s own Code Menu codes are built
 * for dnet.cmnu. Online, the hub's switches read other lines' bytes: Hitfalling read Tilt Cancels'
 * option count (1) and was ON for every player (board card, 2026-12-09: hitfalling the sandbag while
 * queued for Ranked), Parries and most others read text or pointers; and the codesets' add-on slots
 * (0x804E3D70..0x804E3D80: Melee Finish Freeze, Raycast Display, Parry Taunts, Universal Walljumps,
 * Volume Ratio) were past dnet.cmnu's end. Our copy of such a card keeps dnet.cmnu's lines and gets
 * each add-on index and data.cmnu's add-on table pointing at dnet.cmnu's same lines: the k-th line of
 * a text in data.cmnu is the k-th line of that text in dnet.cmnu.
 *
 * P+'s, vBrawl's, REX's, Raturdays', PM Reload's and P+ All-Stars' netplay menus fit their add-on
 * addresses (P+ has no add-ons; the others' dnet.cmnu has data.cmnu's lines in the same places), and
 * their copies keep their files.
 */

const CODE_MENU = 0x804e0000;
const PAGE_HEADER = 0x14;

export type CodeMenuEntries = {
  /** Where each entry starts (pages' lines, comments, prints), with its text. */
  at: Map<number, string>;
  /** Where the walk of the pages ended. */
  end: number;
};

/** The entries of a menu file, walked as the plugin walks them (online_menu.cpp codeMenuNext). */
export function codeMenuEntries(menu: Buffer): CodeMenuEntries {
  const at = new Map<number, string>();
  if (menu.length < 0x40) {
    return { at, end: 0 };
  }
  let q = menu.readUInt32BE(4) - CODE_MENU;
  while (q >= 0x40 && q + 0x20 <= menu.length) {
    let line = q;
    if (menu.readUInt16BE(q) === 0) {
      line = q + PAGE_HEADER;
      if (line + 8 > menu.length) {
        break;
      }
    }
    const size = menu.readUInt16BE(line);
    const type = menu[line + 2];
    if (size < 8 || size & 3 || type > 8 || line + size > menu.length) {
      break;
    }
    const text = (menu[line + 5] << 8) | menu[line + 6];
    const stop = menu.indexOf(0, line + text);
    const last = stop < 0 || stop > line + size ? line + size : stop;
    at.set(line, text < size ? menu.toString("latin1", line + text, last) : "");
    q = line + size;
  }
  return { at, end: q };
}

/** Each entry of `from` as the entry of `to` with the same text and the same rank among those (or none). */
export function lineMap(from: CodeMenuEntries, to: CodeMenuEntries): Map<number, number> {
  const byText = new Map<string, number[]>();
  for (const [offset, text] of to.at) {
    byText.set(text, [...(byText.get(text) ?? []), offset]);
  }
  const seen = new Map<string, number>();
  const out = new Map<number, number>();
  for (const [offset, text] of from.at) {
    const k = seen.get(text) ?? 0;
    seen.set(text, k + 1);
    const there = byText.get(text)?.[k];
    if (there !== undefined && (byText.get(text)?.length ?? 0) === countOf(from, text)) {
      out.set(offset, there);
    }
  }
  return out;
}

function countOf(menu: CodeMenuEntries, text: string): number {
  let n = 0;
  for (const t of menu.at.values()) {
    if (t === text) {
      n++;
    }
  }
  return n;
}

/**
 * An add-on index (a header word 0xFFFFFFFF, then line addresses) built for data.cmnu, with dnet.cmnu's
 * same lines in it; null when it is not data.cmnu's (an address that is no line of it), when every
 * line is where it is in dnet.cmnu already, or when a line has no match there.
 */
export function remapIndex(index: Buffer, data: CodeMenuEntries, map: Map<number, number>): Buffer | null {
  const out = Buffer.from(index);
  let moved = false;
  let pointers = 0;
  for (let i = 0; i + 4 <= index.length; i += 4) {
    const word = index.readUInt32BE(i);
    if (word === 0xffffffff) {
      continue;
    }
    const at = word - CODE_MENU;
    if (!data.at.has(at)) {
      return null;
    }
    const there = map.get(at);
    if (there === undefined) {
      return null;
    }
    pointers++;
    if (there !== at) {
      moved = true;
      out.writeUInt32BE(CODE_MENU + there, i);
    }
  }
  return pointers > 0 && moved ? out : null;
}

/**
 * data.cmnu's add-on table: the run of line addresses after its pages (one per add-on line, the
 * codesets' `<ADDON>_..._LOC` slots), as [offset, line offsets]; null when there is none.
 */
export function addonTable(menu: Buffer, entries: CodeMenuEntries): { at: number; lines: number[] } | null {
  for (let start = entries.end & ~3; start + 4 <= menu.length; start += 4) {
    const lines: number[] = [];
    for (let i = start; i + 4 <= menu.length; i += 4) {
      const at = menu.readUInt32BE(i) - CODE_MENU;
      if (!entries.at.has(at)) {
        break;
      }
      lines.push(at);
    }
    if (lines.length >= 2) {
      return { at: start, lines };
    }
  }
  return null;
}

export type CardFile = { sdPath: string; data: Buffer };

/**
 * The files our copy of a mod's card needs in place of its own so that its add-ons find their lines in
 * dnet.cmnu: each add-on index built for data.cmnu, and dnet.cmnu with data.cmnu's add-on table (its
 * slots holding dnet.cmnu's lines; the file as long as data.cmnu when that is longer). Nothing for a card
 * whose add-on indexes fit dnet.cmnu, or that has none. Reads the card (a few small files); a card it
 * cannot read gets nothing.
 */
export async function netplayMenuFix(image: string, folder: string, log?: (m: string) => void): Promise<CardFile[]> {
  let fat: FatImage | null = null;
  try {
    fat = await FatImage.open(image);
    const dataPath = `/${folder}/pf/menu3/data.cmnu`;
    const dnetPath = `/${folder}/pf/menu3/dnet.cmnu`;
    // The add-ons' sources are beside the codesets (Combo Mode: /ComboMode+/Source, its files in
    // ComboMode+/rsbe): the first of the folder and those above it that has them.
    let addons = "";
    for (const codes of codeFolders(folder)) {
      if (await fat.exists(`/${codes}/Source/CM_Addons`)) {
        addons = `/${codes}/Source/CM_Addons`;
        break;
      }
    }
    if (!(await fat.exists(dataPath)) || !(await fat.exists(dnetPath)) || !addons) {
      return [];
    }
    const data = await fat.readFile(dataPath);
    const dnet = await fat.readFile(dnetPath);
    if (data.equals(dnet)) {
      return [];
    }
    const dataEntries = codeMenuEntries(data);
    const dnetEntries = codeMenuEntries(dnet);
    const map = lineMap(dataEntries, dnetEntries);
    const out: CardFile[] = [];
    for (const addon of await fat.readdir(addons)) {
      if (!addon.isDirectory || addon.name.startsWith(".")) {
        continue;
      }
      const indexPath = `${addons}/${addon.name}/idx.dat`;
      if (!(await fat.exists(indexPath))) {
        continue;
      }
      const fixed = remapIndex(await fat.readFile(indexPath), dataEntries, map);
      if (fixed) {
        out.push({ sdPath: indexPath, data: fixed });
      }
    }
    if (out.length === 0) {
      return [];
    }
    // The codesets' add-on slots, as data.cmnu has them, holding dnet.cmnu's lines. They are past
    // dnet.cmnu's own lines (its table there is read by nothing: the slots are data.cmnu's).
    const table = addonTable(data, dataEntries);
    if (table && table.at >= dnetEntries.end && table.lines.every((l) => map.has(l))) {
      const menu = Buffer.alloc(Math.max(dnet.length, table.at + 4 * table.lines.length));
      dnet.copy(menu);
      table.lines.forEach((l, i) => menu.writeUInt32BE(CODE_MENU + map.get(l)!, table.at + 4 * i));
      if (!menu.equals(dnet)) {
        out.push({ sdPath: dnetPath, data: menu });
      }
    }
    log?.(
      `${folder}'s add-ons are built for data.cmnu: the online card points them at dnet.cmnu's lines (${out
        .map((f) => f.sdPath)
        .join(", ")})`,
    );
    return out;
  } catch (err) {
    log?.(`Could not check ${folder}'s Code Menu on ${image}: ${err instanceof Error ? err.message : String(err)}`);
    return [];
  } finally {
    await fat?.close().catch(() => undefined);
  }
}
