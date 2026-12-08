/**
 * A game's Gecko codes from its SD card (docs/design/sd-only-mods.md): a mod that is only an SD card (Gecko OS's
 * `/codes/RSBE01.gct` + `/gameconfig.txt`, or a mod folder's `NETPLAY.GCT` / `RSBE01.GCT` + `gc.txt`) plays without a
 * launcher: Dolphin installs the codes at boot as Gecko OS did (CardCodes.cpp). The same rules as
 * tools/sdcard/card_codes.py.
 */
import { FatImage } from "@brawl_assets/fat32";
import { mkdir, writeFile } from "fs/promises";
import path from "path";

import { cardCodesPart } from "./build_hash_text";
import type { CardCodeset, ModBuild } from "./types";

/** The games whose codes a card can hold (Dolphin finds any game's hook; only Brawl's are tested). */
const CARD_CODES_GAMES = new Set(["RSBE01"]);

/** Folders a mod's codes are never in (homebrew, Gecko OS's own, the Wii's). */
const NOT_MOD_FOLDERS = new Set(["apps", "codes", "config", "private", "wad", "wads", "riivolution"]);
const ROOT_CONFIGS = ["/gameconfig.txt", "/codes/gameconfig.txt", "/config/gameconfig.txt"];
const FOLDER_CONFIGS = ["gc.txt", "gameconfig.txt"];

export function isCardCodesGame(gameId: string | null | undefined): boolean {
  return !!gameId && CARD_CODES_GAMES.has(gameId.toUpperCase());
}

/** The build boots with its card's codes: it has a card, a codeset was picked, and no launcher (a launcher brings
 * its own). */
export function activeCardCodes(build: Pick<ModBuild, "launcherPath" | "sdPath" | "cardCodes">): CardCodeset | null {
  return !build.launcherPath && build.sdPath && build.cardCodes ? build.cardCodes : null;
}

/** The codeset's part of the build hash (build_hash_text.ts), null for none. */
export function cardCodesKey(build: Pick<ModBuild, "launcherPath" | "sdPath" | "cardCodes">): string | null {
  const codes = activeCardCodes(build);
  return codes ? cardCodesPart(codes) : null;
}

export function sameCardCodeset(a: CardCodeset | null | undefined, b: CardCodeset | null | undefined): boolean {
  return (a ?? null) === (b ?? null) || (!!a && !!b && a.gct === b.gct && (a.config ?? null) === (b.config ?? null));
}

/** A folder's files and folders by lower-case name: their paths. */
async function listing(image: FatImage, dir: string): Promise<Map<string, { path: string; isDirectory: boolean }>> {
  const out = new Map<string, { path: string; isDirectory: boolean }>();
  const entries = await image.readdir(dir).catch(() => []);
  for (const e of entries) {
    if (e.name === "." || e.name === "..") {
      continue;
    }
    out.set(e.name.toLowerCase(), { path: `${dir === "/" ? "" : dir}/${e.name}`, isDirectory: e.isDirectory });
  }
  return out;
}

/** The card's codesets for the game, the one to use first: each mod folder's netplay codes (NETPLAY.GCT, else
 * <ID>.GCT, with its gc.txt), folders in name order, then Gecko OS's /codes/<ID>.gct with the card's
 * gameconfig.txt. */
export async function findCardCodesets(image: FatImage, gameId: string): Promise<CardCodeset[]> {
  const id = gameId.toLowerCase();
  let rootConfig: string | null = null;
  for (const p of ROOT_CONFIGS) {
    const e = await image.stat(p);
    if (e && !e.isDirectory) {
      rootConfig = p;
      break;
    }
  }
  const out: CardCodeset[] = [];
  const root = await listing(image, "/");
  for (const name of [...root.keys()].sort()) {
    const folder = root.get(name)!;
    if (!folder.isDirectory || NOT_MOD_FOLDERS.has(name)) {
      continue;
    }
    const files = await listing(image, folder.path);
    const gct = [files.get("netplay.gct"), files.get(`${id}.gct`)].find((f) => f && !f.isDirectory);
    if (!gct) {
      continue;
    }
    const config = FOLDER_CONFIGS.map((c) => files.get(c)).find((f) => f && !f.isDirectory);
    out.push({ gct: gct.path, config: config?.path ?? rootConfig });
  }
  const codes = (await listing(image, "/codes")).get(`${id}.gct`);
  if (codes && !codes.isDirectory) {
    out.push({ gct: codes.path, config: rootConfig });
  }
  return out;
}

/** The codesets on the card at `sdPath`; none for a game whose codes no card holds. */
export async function readCardCodesets(sdPath: string, gameId: string | null | undefined): Promise<CardCodeset[]> {
  if (!isCardCodesGame(gameId)) {
    return [];
  }
  const image = await FatImage.open(sdPath);
  try {
    return await findCardCodesets(image, gameId!);
  } finally {
    await image.close();
  }
}

/** The files Dolphin's `Dolphin.Core.CardCodes` / `CardCodesConfig` take. */
export type CardCodesFiles = { gct: string; config: string | null };

/** Copies the codeset's files out of the card into `dir` (each launch: the card may have changed). */
export async function extractCardCodes(sdPath: string, codes: CardCodeset, dir: string): Promise<CardCodesFiles> {
  const image = await FatImage.open(sdPath);
  try {
    await mkdir(dir, { recursive: true });
    const gct = path.join(dir, "card.gct");
    await writeFile(gct, await image.readFile(codes.gct));
    let config: string | null = null;
    if (codes.config) {
      config = path.join(dir, "card-config.txt");
      await writeFile(config, await image.readFile(codes.config));
    }
    return { gct, config };
  } finally {
    await image.close();
  }
}
