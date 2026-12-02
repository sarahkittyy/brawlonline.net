// Built-in games (docs/design/play-anything.md): the mods the launcher downloads and keeps up to date by itself.
//
// SPDX-License-Identifier: GPL-3.0-or-later

/** A file of the store, as the catalog names it (its address made absolute). */
export type StoreFile = { url: string; bytes: number };

/**
 * One game of the catalog: a launcher file and an SD card image, played on the player's own disc. The catalog is a
 * file on a web host (`tools/games/games.py publish` writes it), read again at every start and before every install,
 * so a new game or a new release needs no launcher release.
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
  launcher: StoreFile & { name: string; sha256: string };
  card: {
    bytes: number;
    /** The card's root as rooms compare it (DolphinTool sdhash); absent from a catalog made without DolphinTool. */
    root?: string;
    /** What a first install downloads. */
    packedBytes: number;
    index: StoreFile & { sha256: string };
    parts: StoreFile[];
  };
};

/**
 * A picture for a mod the player added themselves: the catalog's `icons`, so a picture is added or changed without
 * a launcher release. Told by its SD card (`card`, the card's root as rooms compare it), or else by its launcher
 * file's SHA-256 (`launcher`, as known_builds.ts names mods). The card says more: REX Raturdays TE boots with the
 * very file REX's offline build does, and only their cards differ, so a rule with a card comes before one with a
 * launcher alone.
 */
export type CatalogIcon = { launcher?: string; card?: string; art: { url: string; cover: boolean } };

/** What the launcher has of a game: its files are in `<games>/<id>/`. */
export type InstalledGame = {
  id: string;
  name: string;
  release: string;
  launcherPath: string;
  sdPath: string;
  /** The catalog's root of the card it holds, when the catalog gave one. */
  cardRoot?: string;
};

/** A download running: `phase` "check" reads the card the launcher has, "download" fetches what differs. */
export type GameJob = { id: string; phase: "check" | "download"; done: number; total: number };

export type GameEntry = {
  game: CatalogGame;
  /** "installed": this release is on this computer; "update": an older one is. */
  status: "notInstalled" | "installed" | "update";
  installedRelease?: string;
};

export type GamesState = {
  /** "unreachable": the catalog could not be read now (the games already installed are still listed). */
  catalog: "ready" | "unreachable";
  /** Where the store keeps discs' box art, by game ID (`<coversUrl>RSBE01.png`); a disc without one has none. */
  coversUrl: string;
  /** Pictures for the player's own mods, by launcher file (the catalog's `icons`). */
  icons?: CatalogIcon[];
  games: GameEntry[];
  job: GameJob | null;
  /** Why the last download stopped, until the next one starts. */
  error: { id: string; message: string } | null;
};

export type GamesService = {
  /** `refresh`: read the catalog again first. */
  getState(refresh?: boolean): Promise<GamesState>;
  /** Downloads the game, or updates it; resolves when it is whole. Rejects with `cancelled` on a cancel. */
  install(id: string): Promise<GamesState>;
  cancel(): Promise<void>;
  /** Deletes the game's files from this computer. */
  remove(id: string): Promise<void>;
  openFolder(id: string): Promise<void>;
  onState(handle: (state: GamesState) => void): () => void;
};
