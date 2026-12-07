// The catalog of built-in games (docs/design/play-anything.md): one JSON file on a web host, read by the launcher at
// every start, so a game or a release is added without a launcher release. Everything in it is checked here: a
// catalog is data from the network, and a game it names is files written to the player's disk.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import type { CardCodeset } from "../mods/types";
import type { CatalogGame, CatalogIcon, CatalogSave, CatalogSource } from "./types";

/** The catalog's shape this launcher reads; a catalog with a newer one is read for what is the same. */
export const CATALOG_FORMAT = 1;
const MAX_GAMES = 200;
const MAX_CARD_BYTES = 64 * 1024 ** 3;
const MAX_LAUNCHER_BYTES = 64 * 1024 ** 2;
const MAX_PARTS = 256;
const MAX_ICONS = 500;
const MAX_SOURCES = 8;
const MAX_ARCHIVE_BYTES = 128 * 1024 ** 3;
/** A Wii game's save is at most 16 MiB of NAND; a catalog's is never near these. */
const MAX_SAVE_FILES = 64;
const MAX_SAVE_BYTES = 64 * 1024 ** 2;
/** A save's file name: a file of the title's `data` folder, never a path. */
const SAVE_NAME = /^[a-z0-9][a-z0-9._-]{0,63}$/;

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const text = (v: unknown, max: number): string | null =>
  typeof v === "string" && v.trim().length > 0 && v.length <= max ? v.trim() : null;
const count = (v: unknown, max: number): number | null =>
  typeof v === "number" && Number.isSafeInteger(v) && v >= 0 && v <= max ? v : null;
const hex = (v: unknown, digits: number): string | null =>
  typeof v === "string" && v.length === digits && /^[0-9a-f]+$/.test(v) ? v : null;

/** A file's address: the catalog's `file` (beside the catalog) or `url`, http(s) only. */
function fileUrl(entry: Record<string, unknown>, base: string): string | null {
  const raw = text(entry.url, 2000) ?? text(entry.file, 500);
  if (!raw) {
    return null;
  }
  try {
    const url = new URL(raw, base);
    return url.protocol === "https:" || url.protocol === "http:" ? url.toString() : null;
  } catch {
    return null;
  }
}

/**
 * A game's official downloads this launcher can read (`sources`); one of a kind it does not know (a newer
 * catalog's) or out of bounds is left out, the others stay.
 */
function parseSources(v: unknown): CatalogSource[] {
  if (!Array.isArray(v)) {
    return [];
  }
  const sources: CatalogSource[] = [];
  for (const entry of v.slice(0, MAX_SOURCES)) {
    if (!isObject(entry) || (entry.kind !== "zip" && entry.kind !== "card")) {
      continue;
    }
    const url = fileUrl({ url: entry.url }, "https://invalid/");
    const bytes = count(entry.bytes, MAX_ARCHIVE_BYTES);
    if (entry.kind === "card") {
      // The card as a plain file: its size is checked against the game's card where the game is read.
      if (url && bytes) {
        sources.push({ kind: "card", url, bytes, downloadBytes: bytes });
      }
      continue;
    }
    const launcherEntry = text(entry.launcher, 500);
    const cardEntry = text(entry.card, 500);
    const downloadBytes = count(entry.downloadBytes, MAX_ARCHIVE_BYTES);
    if (url && bytes !== null && launcherEntry && cardEntry && downloadBytes !== null) {
      sources.push({ kind: "zip", url, bytes, launcherEntry, cardEntry, downloadBytes });
    }
  }
  return sources;
}

/** A game's save (`save`), or null when it is out of bounds or has no banner (the game is kept, without it). */
function parseSave(v: unknown, base: string): CatalogSave | null {
  if (!isObject(v) || !Array.isArray(v.files) || v.files.length === 0 || v.files.length > MAX_SAVE_FILES) {
    return null;
  }
  const url = fileUrl(v, base);
  const bytes = count(v.bytes, MAX_SAVE_BYTES);
  const sha256 = hex(v.sha256, 64);
  const files: CatalogSave["files"] = [];
  let total = 0;
  for (const f of v.files) {
    const name = isObject(f) ? text(f.name, 64) : null;
    const size = isObject(f) ? count(f.bytes, MAX_SAVE_BYTES) : null;
    if (!name || !SAVE_NAME.test(name) || size === null || files.some((g) => g.name === name)) {
      return null;
    }
    total += size;
    files.push({ name, bytes: size });
  }
  // Brawl takes a save without its banner for a broken one, and deletes it.
  if (!url || !bytes || !sha256 || total > MAX_SAVE_BYTES || !files.some((f) => f.name === "banner.bin")) {
    return null;
  }
  return { url, bytes, sha256, files };
}

/** A card-only game's codes on its card (`cardCodes`: paths in the card), or null. */
function parseCardCodes(v: unknown): CardCodeset | null {
  if (!isObject(v)) {
    return null;
  }
  const inCard = (p: string | null) => !!p && p.startsWith("/") && !p.split("/").includes("..");
  const gct = text(v.gct, 200);
  const config = v.config === undefined || v.config === null ? null : text(v.config, 200);
  if (!inCard(gct) || (v.config !== undefined && v.config !== null && !inCard(config))) {
    return null;
  }
  return { gct: gct!, config };
}

/** What a card-only game's entry is read with in place of a launcher (it is taken out again). */
const CARD_ONLY = { name: "card-only.dol", bytes: 0, sha256: "0".repeat(64), file: "card-only.dol" };

/** One game of the catalog, or null when a part of it is missing or out of bounds (the game is left out). A game
 * without a launcher is a mod that is only an SD card (docs/design/sd-only-mods.md): its codes from its card, our
 * store's pack its only download. */
function parseGame(v: unknown, base: string): CatalogGame | null {
  if (!isObject(v) || !isObject(v.card) || !isObject(v.card.index)) {
    return null;
  }
  if (v.launcher === undefined) {
    const cardCodes = parseCardCodes(v.cardCodes);
    const game = cardCodes ? parseGame({ ...v, launcher: CARD_ONLY, sources: undefined }, base) : null;
    if (!game || game.card.parts.length === 0) {
      return null;
    }
    const { launcher: _none, ...rest } = game;
    return { ...rest, cardCodes: cardCodes! };
  }
  if (!isObject(v.launcher)) {
    return null;
  }
  // The id names a folder on the player's disk.
  const id = text(v.id, 40);
  const name = text(v.name, 80);
  const release = text(v.release, 60);
  const disc = text(v.disc, 6);
  const launcherName = text(v.launcher.name, 120);
  // Our store's copy: absent when the store does not serve the game.
  const launcherUrl = v.launcher.file === undefined && v.launcher.url === undefined ? null : fileUrl(v.launcher, base);
  const storeParts: unknown = v.card.parts === undefined ? [] : v.card.parts;
  const launcherBytes = count(v.launcher.bytes, MAX_LAUNCHER_BYTES);
  const launcherSha = hex(v.launcher.sha256, 64);
  const cardBytes = count(v.card.bytes, MAX_CARD_BYTES);
  // A card's own file is that card (its size), and its launcher file is our store's.
  const sources = parseSources(v.sources).filter(
    (s) => s.kind !== "card" || (s.bytes === cardBytes && launcherUrl !== null),
  );
  const packedBytes = v.card.packedBytes === undefined ? 0 : count(v.card.packedBytes, MAX_CARD_BYTES);
  const indexUrl = fileUrl(v.card.index, base);
  const indexBytes = count(v.card.index.bytes, 64 * 1024 ** 2);
  const indexSha = hex(v.card.index.sha256, 64);
  if (
    !id ||
    !/^[a-z0-9][a-z0-9-]*$/.test(id) ||
    !name ||
    !release ||
    !disc ||
    !/^[A-Z0-9]{6}$/.test(disc) ||
    !launcherName ||
    /[\\/:*?"<>|]/.test(launcherName) ||
    !/\.(elf|dol)$/i.test(launcherName) ||
    (launcherUrl === null && (v.launcher.file !== undefined || v.launcher.url !== undefined)) ||
    launcherBytes === null ||
    !launcherSha ||
    cardBytes === null ||
    cardBytes === 0 ||
    packedBytes === null ||
    !indexUrl ||
    indexBytes === null ||
    !indexSha ||
    !Array.isArray(storeParts) ||
    storeParts.length > MAX_PARTS
  ) {
    return null;
  }
  const parts: CatalogGame["card"]["parts"] = [];
  for (const part of storeParts) {
    const url = isObject(part) ? fileUrl(part, base) : null;
    const bytes = isObject(part) ? count(part.bytes, MAX_CARD_BYTES) : null;
    if (!url || bytes === null) {
      return null;
    }
    parts.push({ url, bytes });
  }
  if (parts.reduce((n, p) => n + p.bytes, 0) !== packedBytes) {
    return null;
  }
  // Somewhere to get it from: its makers' download, or our store's launcher file and pack (both, or it is half
  // there; our launcher file alone goes with its makers' card file).
  const stored = launcherUrl !== null && parts.length > 0;
  const launcherOnly = launcherUrl !== null && parts.length === 0;
  if (
    (parts.length > 0 && launcherUrl === null) ||
    (launcherOnly && !sources.some((s) => s.kind === "card")) ||
    (!stored && sources.length === 0)
  ) {
    return null;
  }
  const artUrl = isObject(v.art) ? fileUrl(v.art, base) : null;
  const tagline = text(v.tagline, 60);
  const root = hex(v.card.root, 64);
  const save = v.save === undefined ? null : parseSave(v.save, base);
  return {
    id,
    name,
    release,
    disc,
    ...(tagline ? { tagline } : {}),
    ...(artUrl ? { art: { url: artUrl, cover: isObject(v.art) && v.art.cover === true } } : {}),
    launcher: {
      name: launcherName,
      bytes: launcherBytes,
      sha256: launcherSha,
      ...(launcherUrl ? { url: launcherUrl } : {}),
    },
    card: {
      bytes: cardBytes,
      ...(root ? { root } : {}),
      packedBytes,
      index: { url: indexUrl, bytes: indexBytes, sha256: indexSha },
      parts,
    },
    ...(sources.length > 0 ? { sources } : {}),
    ...(save ? { save } : {}),
  };
}

/**
 * The catalog's pictures for mods players add themselves (`icons`: `{ card?: <root>, launcher?: <sha256>, file |
 * url, cover? }`). A rule with a `card` is that card's, whatever launcher it names (it names one for the launchers
 * from before cards, which take the first rule of each launcher); a rule without is its launcher's. The first rule
 * of a card or of a launcher holds. None from a catalog without them, or one that cannot be read: pictures are
 * never worth an error.
 */
export function parseCatalogIcons(json: string, base: string): CatalogIcon[] {
  let value: unknown;
  try {
    value = JSON.parse(json);
  } catch {
    return [];
  }
  if (!isObject(value) || !Array.isArray(value.icons)) {
    return [];
  }
  const icons: CatalogIcon[] = [];
  const seen = new Set<string>();
  for (const entry of value.icons.slice(0, MAX_ICONS)) {
    if (!isObject(entry)) {
      continue;
    }
    const card = hex(entry.card, 64);
    const launcher = hex(entry.launcher, 64);
    const url = fileUrl(entry, base);
    const key = card ? `card:${card}` : launcher ? `launcher:${launcher}` : null;
    if (key && url && !seen.has(key)) {
      seen.add(key);
      icons.push({ ...(card ? { card } : { launcher: launcher! }), art: { url, cover: entry.cover === true } });
    }
  }
  return icons;
}

/** The games of a catalog file read from `base` (its own address). Throws when it is no catalog at all. */
export function parseCatalog(json: string, base: string): CatalogGame[] {
  let value: unknown;
  try {
    value = JSON.parse(json);
  } catch {
    throw new Error("The list of games could not be read.");
  }
  if (!isObject(value) || typeof value.format !== "number" || !Array.isArray(value.games)) {
    throw new Error("The list of games could not be read.");
  }
  const games: CatalogGame[] = [];
  const seen = new Set<string>();
  for (const entry of value.games.slice(0, MAX_GAMES)) {
    const game = parseGame(entry, base);
    if (game && !seen.has(game.id)) {
      seen.add(game.id);
      games.push(game);
    }
  }
  return games;
}
