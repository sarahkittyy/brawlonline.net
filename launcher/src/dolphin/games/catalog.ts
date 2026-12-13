// The catalog of built-in games (docs/design/play-anything.md): one JSON file on a web host, read by the launcher at
// every start, so a game or a release is added without a launcher release. Everything in it is checked here: a
// catalog is data from the network, and a game it names is files written to the player's disk.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import type { CardCodeset } from "../mods/types";
import type {
  CatalogGame,
  CatalogHome,
  CatalogIcon,
  CatalogRelease,
  CatalogSave,
  CatalogSource,
  StoreFile,
} from "./types";

/** The catalog's shape this launcher reads; a catalog with a newer one is read for what is the same. */
export const CATALOG_FORMAT = 1;
/**
 * The newest `ahead` block this launcher reads (docs/design/mod-releases.md section 8). A catalog's `ahead` lists
 * blocks of games (`{ level, games }`) that launchers from before a block's level do not read: a release staged
 * there is the game for launchers of that level and up while older launchers keep reading `games`. Launchers before
 * this one read no `ahead` at all.
 */
export const CATALOG_AHEAD_LEVEL = 2;
const MAX_AHEAD = 8;
const MAX_GAMES = 200;
const MAX_CARD_BYTES = 64 * 1024 ** 3;
const MAX_LAUNCHER_BYTES = 64 * 1024 ** 2;
const MAX_PARTS = 256;
const MAX_ICONS = 500;
const MAX_SOURCES = 8;
const MAX_ARCHIVE_BYTES = 128 * 1024 ** 3;
const MAX_RELEASES = 64;
const MAX_LIST_BYTES = 256 * 1024 ** 2;
/** A Wii game's save is at most 16 MiB of NAND; a catalog's is never near these. */
const MAX_SAVE_FILES = 64;
const MAX_SAVE_BYTES = 64 * 1024 ** 2;

/**
 * The names the launcher shows for catalog games whose catalog name is not the one players see. vBrawl is Brawl's own
 * gameplay set up for netplay, so the launcher and the game call it Brawl (board card, 2026-12-09); the catalog, and so
 * older launchers, still say "vBrawl". REX Raturdays TE is R+ since its 2026-12-10 release: an install recorded under the
 * old name, and the catalog's older entry, read R+ too.
 */
const SHOWN_NAMES: Readonly<Record<string, string>> = { vbrawl: "Brawl", "rex-raturdays-te": "R+" };

/** The name the launcher shows for catalog game `id`, the catalog (or an installed record) calling it `name`. */
export function catalogGameName(id: string, name: string): string {
  return SHOWN_NAMES[id] ?? name;
}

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

/** A card's list of files (`card.files`) and its packs (`card.packs`), or null when it has none or they are out of
 * bounds. `packs` absent: the store does not serve the pieces (the list alone checks a download). */
function parseFiles(
  card: Record<string, unknown>,
  base: string,
): { files: StoreFile & { sha256: string }; packs?: StoreFile[]; download?: number } | null {
  if (!isObject(card.files)) {
    return null;
  }
  const url = fileUrl(card.files, base);
  const bytes = count(card.files.bytes, MAX_LIST_BYTES);
  const sha256 = hex(card.files.sha256, 64);
  if (!url || !bytes || !sha256) {
    return null;
  }
  const files = { url, bytes, sha256 };
  if (card.packs === undefined) {
    return { files };
  }
  if (!Array.isArray(card.packs) || card.packs.length > MAX_PARTS) {
    return null;
  }
  const packs: StoreFile[] = [];
  for (const pack of card.packs) {
    const packUrl = isObject(pack) ? fileUrl(pack, base) : null;
    const packBytes = isObject(pack) ? count(pack.bytes, MAX_CARD_BYTES) : null;
    if (!packUrl || packBytes === null) {
      return null;
    }
    packs.push({ url: packUrl, bytes: packBytes });
  }
  const download = count(card.download, MAX_CARD_BYTES);
  return { files, packs, ...(download !== null ? { download } : {}) };
}

/** A game's older releases (`releases`, newest first): one out of bounds is left out, the others stay. */
function parseReleases(v: unknown, base: string, current: string): CatalogRelease[] {
  if (!Array.isArray(v)) {
    return [];
  }
  const releases: CatalogRelease[] = [];
  for (const entry of v.slice(0, MAX_RELEASES)) {
    if (!isObject(entry) || !isObject(entry.card)) {
      continue;
    }
    const release = text(entry.release, 60);
    const cardBytes = count(entry.card.bytes, MAX_CARD_BYTES);
    const listed = parseFiles(entry.card, base);
    const root = hex(entry.card.root, 64);
    if (
      !release ||
      release === current ||
      releases.some((r) => r.release === release) ||
      !cardBytes ||
      !listed?.packs
    ) {
      continue;
    }
    let launcher: CatalogRelease["launcher"];
    let cardCodes: CatalogRelease["cardCodes"];
    if (isObject(entry.launcher)) {
      const name = text(entry.launcher.name, 120);
      const url = fileUrl(entry.launcher, base);
      const bytes = count(entry.launcher.bytes, MAX_LAUNCHER_BYTES);
      const sha256 = hex(entry.launcher.sha256, 64);
      if (!name || /[\\/:*?"<>|]/.test(name) || !/\.(elf|dol)$/i.test(name) || !url || bytes === null || !sha256) {
        continue;
      }
      launcher = { name, url, bytes, sha256 };
    } else {
      cardCodes = parseCardCodes(entry.cardCodes) ?? undefined;
      if (!cardCodes) {
        continue;
      }
    }
    releases.push({
      release,
      ...(launcher ? { launcher } : { cardCodes }),
      card: {
        bytes: cardBytes,
        ...(root ? { root } : {}),
        files: listed.files,
        packs: listed.packs,
        download: listed.download ?? listed.packs.reduce((n, p) => n + p.bytes, 0),
      },
    });
  }
  return releases;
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
    if (!game || (game.card.parts.length === 0 && !game.card.packs?.length)) {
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
  // Its card as its files: a list that is not right is left out (the game is got from its pack, as before).
  const listed = parseFiles(v.card, base);
  const packs = listed?.packs ?? [];
  // Somewhere to get it from: its makers' download, or our store's launcher file and pack (both, or it is half
  // there; our launcher file alone goes with its makers' card file).
  const stored = launcherUrl !== null && (parts.length > 0 || packs.length > 0);
  const launcherOnly = launcherUrl !== null && parts.length === 0 && packs.length === 0;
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
  const releases = parseReleases(v.releases, base, release);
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
      ...(listed ? { files: listed.files } : {}),
      ...(listed?.packs
        ? { packs: listed.packs, download: listed.download ?? listed.packs.reduce((n, p) => n + p.bytes, 0) }
        : {}),
    },
    ...(sources.length > 0 ? { sources } : {}),
    ...(save ? { save } : {}),
    ...(releases.length > 0 ? { releases } : {}),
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

/** A catalog game's id as the catalog writes it (and "pplus", Project+, in `home`). */
const GAME_ID = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const MAX_HOME = 64;

/**
 * Home's chips (`home`: `{ featured: [ids], more?: [ids] }`), or null when the catalog has none or it can't be read:
 * the launcher's own list then. An id twice, or not an id, is left out; one in both lists is featured.
 */
export function parseCatalogHome(json: string): CatalogHome | null {
  let value: unknown;
  try {
    value = JSON.parse(json);
  } catch {
    return null;
  }
  const home = isObject(value) ? value.home : null;
  if (!isObject(home) || !Array.isArray(home.featured)) {
    return null;
  }
  const seen = new Set<string>();
  const ids = (v: unknown) =>
    (Array.isArray(v) ? v.slice(0, MAX_HOME) : []).flatMap((id): string[] => {
      if (typeof id !== "string" || !GAME_ID.test(id) || seen.has(id)) {
        return [];
      }
      seen.add(id);
      return [id];
    });
  const featured = ids(home.featured);
  return { featured, more: ids(home.more) };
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
  // The `ahead` blocks of this launcher's level and below, the highest first, then `games`: a game's first entry that
  // can be read is its entry. It keeps the place of the game's entry in `games` (the list's order is `games`'); a
  // game only `ahead` has comes after them.
  const ahead = Array.isArray(value.ahead)
    ? value.ahead
        .slice(0, MAX_AHEAD)
        .flatMap((block) => {
          const level = isObject(block) ? count(block.level, 1_000_000) : null;
          return isObject(block) && level !== null && level <= CATALOG_AHEAD_LEVEL && Array.isArray(block.games)
            ? [{ level, games: block.games as unknown[] }]
            : [];
        })
        .sort((a, b) => b.level - a.level)
        .flatMap((block) => block.games)
    : [];
  const first = new Map<string, CatalogGame>();
  for (const entry of [...ahead, ...value.games].slice(0, MAX_GAMES)) {
    const game = parseGame(entry, base);
    if (game && !first.has(game.id)) {
      first.set(game.id, { ...game, name: catalogGameName(game.id, game.name) });
    }
  }
  const listed = value.games.flatMap((entry) => (isObject(entry) && typeof entry.id === "string" ? [entry.id] : []));
  const order = [...new Set([...listed, ...first.keys()])];
  return order.flatMap((id) => first.get(id) ?? []);
}
