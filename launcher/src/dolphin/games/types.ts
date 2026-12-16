// Built-in games (docs/design/play-anything.md): the mods the launcher downloads and keeps up to date by itself.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import type { CardCodeset } from "../mods/types";

/** A file of the store, as the catalog names it (its address made absolute). */
export type StoreFile = { url: string; bytes: number };

/**
 * A game's official download:
 * - `zip`: an archive its makers publish (a GitHub release asset, a shared Google Drive file) that holds its launcher
 *   file and its card. Only those two entries are fetched, by Range requests.
 * - `card`: the card itself, a plain file its makers publish (vBrawl's `vBrawl_V4.raw` release asset). It is fetched
 *   by Range requests chunk by chunk, the chunks the player's card lacks only, each checked against the index; the
 *   launcher file comes from our store (`launcher.url`), so a game with one has it.
 */
export type CatalogSource =
  | {
      kind: "zip";
      url: string;
      /** The archive's size: an archive of another size has changed since it was published, and is not used. */
      bytes: number;
      /** The launcher file's and the card's paths in the archive. */
      launcherEntry: string;
      cardEntry: string;
      /** What an install fetches from it: the two entries, packed. */
      downloadBytes: number;
    }
  | {
      kind: "card";
      url: string;
      /** The card's size (the game's `card.bytes`). */
      bytes: number;
      /** What a first install fetches from it: the whole card. */
      downloadBytes: number;
    };

/**
 * One game of the catalog: a launcher file and an SD card image, played on the player's own disc. The catalog is a
 * file on a web host (`tools/games/games.py publish` writes it), read again at every start and before every install,
 * so a new game or a new release needs no launcher release.
 *
 * Where its files come from is the catalog's to say, game by game (docs/design/play-anything.md section 0.3):
 * - its makers' downloads only: `sources`, and no `launcher.url` or `card.parts` (with a `card` source: the launcher
 *   file from our store, `launcher.url` and no `card.parts`);
 * - its makers' downloads, our store as the backup: `sources`, `launcher.url` and `card.parts`;
 * - our store only: no `sources`.
 * The makers' downloads are tried first, in order, and our store last; a failure goes on to the next one.
 */
export type CatalogGame = {
  id: string;
  name: string;
  /** The release, as its makers name it ("1.1.1", "Release 0½ Hotfix 1"). */
  release: string;
  /** A few words under the name, if the catalog has any. */
  tagline?: string;
  /** The disc it is played on (a game ID: "RSBE01"). */
  disc: string;
  /** Its picture; `cover`: box art, shown whole, else a logo on a dark tile. */
  art?: { url: string; cover: boolean };
  /** `url`: our store's copy, when it has one. Absent: a mod that is only an SD card, served by our store alone, its
   * codes from its card (`cardCodes`, docs/design/sd-only-mods.md). */
  launcher?: { name: string; bytes: number; sha256: string; url?: string };
  /** Without a launcher: the card's codes Dolphin installs at boot. */
  cardCodes?: CardCodeset;
  card: {
    bytes: number;
    /** The card's root as rooms compare it (DolphinTool sdhash); absent from a catalog made without DolphinTool. */
    root?: string;
    /** Our store's pack: its size, 0 without one. */
    packedBytes: number;
    /** The card's chunks and their hashes: every download of the card is checked against it, whoever served it. */
    index: StoreFile & { sha256: string };
    /** Our store's pack, in parts; none when the store does not serve the game. */
    parts: StoreFile[];
    /** The card as its files (dolphin_games' card_files.rs): what a download is made from where the catalog has it, so an update
     * fetches the files that changed wherever they are on the card. */
    files?: StoreFile & { sha256: string };
    /** Our store's packs of its pieces (also older releases' packs: releases share them); absent when the store
     * does not serve it. */
    packs?: StoreFile[];
    /** What a first install fetches from `packs`. */
    download?: number;
  };
  /** Its makers' downloads, tried before our store (absent: our store only). */
  sources?: CatalogSource[];
  /** The save the game starts from, its makers' own (their rules: items off), from our store. */
  save?: CatalogSave;
  /** Its older releases, newest first: kept in our store for the replays played on them. */
  releases?: CatalogRelease[];
};

/**
 * An older release of a catalog game: its launcher file (our store's) and its card as its files. Replays play on the
 * release they were played on, so the launcher gets an older one beside the game when a replay needs it.
 */
export type CatalogRelease = {
  release: string;
  launcher?: { name: string; bytes: number; sha256: string; url: string };
  cardCodes?: CardCodeset;
  card: {
    bytes: number;
    root?: string;
    files: StoreFile & { sha256: string };
    packs: StoreFile[];
    download: number;
  };
};

/**
 * A game's save as its makers ship it in their Dolphin (Sys/NetplaySave): without it a game's first room made a new
 * save, with Brawl's own rules (items on). One file in our store, the save's files one after another, deflated (raw);
 * `files` says where each ends. Its files go into the title's `data` folder.
 */
export type CatalogSave = StoreFile & { sha256: string; files: { name: string; bytes: number }[] };

/** What a first install of `game` downloads: from its makers' first download, else from our store. */
export function gameDownloadBytes(game: CatalogGame): number {
  return game.sources?.[0]?.downloadBytes ?? (game.card.packs ? game.card.download ?? 0 : game.card.packedBytes);
}

/**
 * A picture for a mod the player added themselves: the catalog's `icons`, so a picture is added or changed without
 * a launcher release. Told by its SD card (`card`, the card's root as rooms compare it), or else by its launcher
 * file's SHA-256 (`launcher`, as dolphin_mods' known_builds.rs names mods). The card says more: REX Raturdays TE boots with the
 * very file REX's offline build does, and only their cards differ, so a rule with a card comes before one with a
 * launcher alone.
 */
export type CatalogIcon = { launcher?: string; card?: string; art: { url: string; cover: boolean } };

/**
 * Home's game chips as the catalog sets them (`home`; docs/design/every-game.md §1.1), so the list changes without a
 * launcher release: `featured`, the games on every player's line by default, in this order; `more`, games with a chip
 * that start in "+N more" (a player can put them on their line). Ids are catalog game ids, and "pplus" for Project+.
 */
export type CatalogHome = { featured: string[]; more: string[] };

/** What the launcher has of a game: its files are in `<games>/<id>/`. */
export type InstalledGame = {
  id: string;
  name: string;
  release: string;
  /** null: a mod that is only an SD card (`cardCodes`). */
  launcherPath: string | null;
  sdPath: string;
  /** The catalog's root of the card it holds, when the catalog gave one. */
  cardRoot?: string;
  /** A card-only game's codes on its card. */
  cardCodes?: CardCodeset;
  /** Its files are the player's own copy of the game, used where they are (not under `<games>/<id>/`). */
  own?: boolean;
  /** Its launcher file or its card is gone (deleted outside the launcher): it is downloaded again. */
  missing?: boolean;
  /** A download of it that did not finish (cancelled, failed, or running): not a game to play. */
  partial?: boolean;
  /** The catalog's save of it (`CatalogSave`), as files: a NAND title's `data` folder. */
  saveDir?: string;
};

/**
 * An older release of a catalog game on this computer (`<games>/<id>/releases/<release>/`), got for the replays
 * played on it; not a game of the list.
 */
export type KeptRelease = {
  id: string;
  release: string;
  /** null: a mod that is only an SD card (`cardCodes`). */
  launcherPath: string | null;
  sdPath: string;
  cardRoot?: string;
  cardCodes?: CardCodeset;
  /** Why it was got and when (ISO time), when that was noted. */
  reason?: KeptReleaseReason;
  at?: string;
};

/** Why an older release was got: for a replay played on it (the replay dialog), or Settings > Mod Versions' Download. */
export type KeptReleaseReason = "replay" | "download";

/** What a game takes on this computer (Settings > Mod Versions). */
export type GameOnDisk = {
  id: string;
  name: string;
  release: string;
  /** Its files (the player's own copy's, for `own`), without its older releases. */
  bytes: number;
  own?: boolean;
  /** A download of it that did not finish. */
  partial?: boolean;
  /** Its older releases kept for replays, whole ones only. */
  releases: { release: string; bytes: number; reason?: KeptReleaseReason; at?: string }[];
};

/**
 * A download running: `phase` "check" reads the card the launcher has, "download" fetches what differs (or the
 * card packed, from its makers' download), "unpack" unpacks that.
 */
export type GameJob = {
  id: string;
  /** An older release's download (`installRelease`); none for the game's newest. */
  release?: string;
  phase: "check" | "download" | "unpack";
  done: number;
  total: number;
};

export type GameEntry = {
  game: CatalogGame;
  /** "installed": this release is on this computer; "update": an older one is. */
  status: "notInstalled" | "installed" | "update";
  installedRelease?: string;
  /** It was on this computer and its files are gone (status "notInstalled"): Play downloads it again. */
  missing?: boolean;
};

export type GamesState = {
  /** "unreachable": the catalog could not be read now (the games already installed are still listed). */
  catalog: "ready" | "unreachable";
  /** Where the store keeps discs' box art, by game ID (`<coversUrl>RSBE01.png`); a disc without one has none. */
  coversUrl: string;
  /** Pictures for the player's own mods, by launcher file (the catalog's `icons`). */
  icons?: CatalogIcon[];
  /** Home's chips (the catalog's `home`); absent: the catalog has none (the launcher's own list then). */
  home?: CatalogHome;
  games: GameEntry[];
  job: GameJob | null;
  /** Games whose download waits for the one running (one runs at a time), in the order they will run. */
  queued?: string[];
  /** Why the last download stopped, until the next one starts. */
  error: { id: string; message: string } | null;
};

export type GamesService = {
  /** `refresh`: read the catalog again first. */
  getState(refresh?: boolean): Promise<GamesState>;
  /** Downloads the game, or updates it; resolves when it is whole. Rejects with `cancelled` on a cancel. */
  install(id: string): Promise<GamesState>;
  /** Downloads an older release of the game beside it (for its replays); the newest is `install`. `reason`: noted
   * (default "replay"). */
  installRelease(id: string, release: string, reason?: KeptReleaseReason): Promise<GamesState>;
  cancel(): Promise<void>;
  /** Deletes the game's files from this computer. */
  remove(id: string): Promise<void>;
  /** Deletes an older release of the game kept for replays. */
  removeRelease(id: string, release: string): Promise<void>;
  /** The games on this computer and what each takes. */
  onDisk(): Promise<GameOnDisk[]>;
  openFolder(id: string): Promise<void>;
  onState(handle: (state: GamesState) => void): () => void;
};
