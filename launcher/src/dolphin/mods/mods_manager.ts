import type { PublicModRoom } from "@accounts/types";
import { PPLUS_NETPLAY_LAUNCHER_DOL } from "@common/product";
import type { SettingsManager } from "@settings/settings_manager";
import { randomUUID } from "crypto";
import electronLog from "electron-log";
import { mkdir, readFile, stat, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { throttleProgress } from "utils/copy_file";

import { BRAWL_NTSC_U_DISC } from "../brawl_disc";
import type { InstalledGame } from "../games/types";
import { correctRoomCode } from "../hand_off_target";
import { BRAWL_SAVE_DIR } from "../install/brawl_save";
import { NETPLAY_SAVE_DIR, PPLUS_RELEASE } from "../install/pplus_release";
import type { DolphinManager } from "../manager";
import { DolphinLaunchType } from "../types";
import { BUILD_HASH_VERSION, buildHashKey, combineBuildHash, computeBuildParts, sdHashKey } from "./build_hash";
import { cardCodesKey, isCardCodesGame, readCardCodesets, sameCardCodeset } from "./card_codes";
import type { RoomCode } from "./code_keys";
import { codeKey, roomCodesFromLists } from "./code_keys";
import { roomCodes } from "./code_rules";
import {
  cleanCodes,
  codeLists,
  dolphinCodes,
  ownDolphinCodes,
  parseDatabaseCodes,
  recommendedCodes,
  startingCodes,
  updateRecommended,
} from "./codes";
import { defaultControllerKind, readDolphinControllers } from "./controllers";
import { discIdentity, isBrawlGameId, readDiscInfo } from "./disc_info";
import { findModParts } from "./folder_import";
import { gcSaveDir, importGcSave, summarizeGcSave } from "./gc_save";
import { knownDiscName, knownModName } from "./known_builds";
import type { ModsOfflineSaves, ModsRoomArg } from "./mods_args";
import type { CatalogNewest } from "./online_release";
import { identifyPlusFamilyCard } from "./plus_family";
import { readModRoomStatus, writeModRoomRequest } from "./room_files";
import { discLabel, matchRoom } from "./room_match";
import type { RoomSaveStore } from "./room_save";
import { clearStartSaves, emptyCollectVff, isBrawlTitle, noRoomSaves, packRoomSave, writeStartSave } from "./room_save";
import {
  findDolphinSaveNear,
  findOwnDolphinSave,
  importSave,
  moveSaveStore,
  ownDolphinUserFolders,
  sameSave,
  saveStoreDir,
  summarizeSave,
  titleDataDir,
  titleGameId,
} from "./save_import";
import type { SdHashFn } from "./sd_hash";
import { sdCardRoot } from "./sd_hash";
import type { SdListingStore } from "./sd_listing";
import { checkRoomCard, compareSdListing, noListings, readSdListing } from "./sd_listing";
import type { SearchRoom } from "./search_room";
import { searchMoveTarget, searchRoomSlotsToClose } from "./search_room";
import type {
  CardCodeset,
  DolphinControllers,
  ModBuild,
  ModBuildCodes,
  ModBuildFile,
  ModBuildFiles,
  ModBuildInput,
  ModCode,
  ModCodeLists,
  ModFolderParts,
  ModRoomBuild,
  ModRoomRequest,
  ModRoomStatus,
  ModSaveImportResult,
  ModSaveInfo,
  ModsController,
  ModSdCardCheck,
  ModsEvent,
  ModsHostOptions,
  ModsJoinByCodeOptions,
  ModsJoinByCodeResult,
  ModsJoinOptions,
  ModsJoinResult,
  ModsRoomCardsOptions,
  ModsState,
} from "./types";

const log = electronLog.scope("dolphin/mods");

/** The code database Dolphin's Download Codes reads (codes.rc24.xyz, geckocodes.org's mirror): a
 * game's codes, kept a week in the netplay User folder's cache. */
const CODE_DATABASE_URL = "https://codes.rc24.xyz/txt.php?txt=";
const CODE_DATABASE_KEEP_MS = 7 * 24 * 3600 * 1000;

/** A game's codes in the code database (geckocodes.org's text), null when it has none. A copy
 * fetched in the last week is used, or an older one when the database can't be reached. */
export async function fetchCodeDatabase(cacheDir: string, gameId: string): Promise<string | null> {
  if (!/^[A-Z0-9]{4,6}$/.test(gameId)) {
    return null;
  }
  const file = path.join(cacheDir, `${gameId}.txt`);
  const cachedAt = (await stat(file).catch(() => null))?.mtimeMs;
  const cached = cachedAt !== undefined ? await readFile(file, "utf8").catch(() => null) : null;
  if (cached !== null && cachedAt !== undefined && Date.now() - cachedAt < CODE_DATABASE_KEEP_MS) {
    return cached || null;
  }
  try {
    const response = await fetch(CODE_DATABASE_URL + gameId, { signal: AbortSignal.timeout(15000) });
    if (!response.ok && response.status !== 404) {
      throw new Error(`The code database answered ${response.status}.`);
    }
    const text = response.ok ? await response.text() : "";
    await mkdir(cacheDir, { recursive: true });
    await writeFile(file, text);
    return text || null;
  } catch (err) {
    if (cached !== null) {
      log.warn(`The code database for ${gameId}: ${err}; using the copy kept before`);
      return cached || null;
    }
    throw err;
  }
}

/** How often the room file is read while Dolphin runs a room. */
const POLL_MS = 500;
/** A search's slot asked closed is asked again after this long when the room still shows it open. */
const SEARCH_SLOT_RETRY_MS = 2000;
/** How long a search's room has to close when it moves to another search's room. */
const SEARCH_LEAVE_MS = 15_000;
/** A move whose join fails this soon opens the player's search room again. */
const SEARCH_MOVE_BACK_MS = 60_000;
/** How often a search waiting alone reads the public rooms for another search's room of its game. */
const SEARCH_LIST_MS = 4000;
/** How long another search's room has to stay listed before this search's room moves to it (not a room the list
 * still shows after it closed). */
const SEARCH_MOVE_AFTER_MS = 3000;
const MAX_BUILD_NAME = 64;
/** How long a room card's listing fetched for the SD card question is kept for the join its answer
 * starts (the player reads the question first). */
const LISTING_KEEP_MS = 10 * 60_000;

/** A room code as players type it: letters and digits (mm's codes are upper case). */
export function normalizeRoomCode(code: string): string | null {
  const c = correctRoomCode(code.trim().toUpperCase());
  return /^[A-Z0-9]{2,16}$/.test(c) ? c : null;
}

function cleanName(name: string, fallback: string): string {
  // Control characters (a pasted name) are dropped.
  const printable = Array.from(name)
    .filter((c) => c >= " " && c !== "\u007f")
    .join("");
  const n = printable.trim().slice(0, MAX_BUILD_NAME);
  return n || fallback.slice(0, MAX_BUILD_NAME);
}

/** A name for a build the player did not name: the known mod's or game's, else the launcher's file
 * name for a mod, else the disc's title. */
export function autoName(build: Pick<ModBuild, "gameTitle" | "launcherPath" | "parts" | "discPath">): string {
  const mod = knownModName(build.parts?.launcher);
  if (mod) {
    return mod;
  }
  if (build.launcherPath) {
    return path.basename(build.launcherPath).replace(/\.(dol|elf)$/i, "");
  }
  return knownDiscName(build.parts?.disc) ?? build.gameTitle ?? path.basename(build.discPath);
}

/** A file of a build the player added earlier: still where it was, or what to do about it. */
async function assertBuildFile(build: ModBuild, file: string | null, what: string): Promise<void> {
  if (!file) {
    return;
  }
  const s = await stat(file).catch(() => null);
  if (!s || !s.isFile()) {
    throw new Error(
      `Can't find the ${what} for ${build.name}: "${path.basename(file)}" is no longer in ` +
        `${path.dirname(file)}. If you moved or renamed it, put it back, or remove ${build.name} ` +
        `and add it again from where it is now.`,
    );
  }
}

async function isFile(file: string): Promise<boolean> {
  return !!(await stat(file).catch(() => null))?.isFile();
}

/**
 * In a build's save store (`<User>/Saves/<16 hex>/`, beside its `title` folder) once it has started from its catalog
 * game's save (`seedCatalogSave`): the game's id. Dolphin copies only the title's save out of a store.
 */
export const CATALOG_SAVE_MARK = ".catalog-save";

/** The same file (Windows and macOS do not tell "User" from "user"). */
function samePath(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) {
    return !a && !b;
  }
  const norm = (p: string) => (process.platform === "linux" ? path.resolve(p) : path.resolve(p).toLowerCase());
  return norm(a) === norm(b);
}

async function assertFile(file: string | null, what: string): Promise<void> {
  if (!file) {
    return;
  }
  const s = await stat(file).catch(() => null);
  if (!s || !s.isFile()) {
    throw new Error(`The ${what} was not found: ${file}`);
  }
}

/**
 * The Brawl Mods tab's state in the main process (docs/design/brawl-mods.md §3, §4, §8): the
 * player's builds (settings `modBuilds`), their hashes, and the room our Dolphin runs.
 */
/** The build with `cardCodes` as its card's codes: its hash follows at once when its files are hashed (the
 * codeset is not a file: the disc is not read again). */
export function withCardCodes(build: ModBuild, cardCodes: ModBuild["cardCodes"]): ModBuild {
  const next: ModBuild = { ...build, cardCodes };
  if (next.parts) {
    const parts = { ...next.parts };
    const codes = cardCodesKey(next);
    if (codes) {
      parts.codes = codes;
    } else {
      delete parts.codes;
    }
    next.parts = parts;
    next.hash = combineBuildHash(parts);
  }
  return next;
}

/** A build as a room shows it: its hash and name, and the parts rooms compare (docs/design/
 * brawl-mods.md §6.5), when it has them all: the disc, and the SD card's root ("" for none). */
export function roomBuild(build: ModBuild): ModRoomBuild {
  const out: ModRoomBuild = { hash: build.hash!, name: build.name };
  const parts = build.parts;
  if (parts && (!build.sdPath || parts.sdCard)) {
    out.disc = parts.disc;
    out.discLabel = discLabel(build);
    out.sd = build.sdPath ? parts.sdCard! : "";
  }
  return out;
}

/** What a lobby's starter boots its game with (docs/design/room-lobby.md): the room's codes from its own lists, and
 * the folder of the save the game starts from (room_save.ts: the host's, from the room), null for none. */
type LobbyStart = { codes: RoomCode[]; save: { dir: string } | null };

/** A lobby starter's part of the room argument. */
function starterArgs(start: LobbyStart): Partial<Extract<ModsRoomArg, { join: string }>> {
  return {
    starter: true,
    ...(start.codes.length > 0 ? { codes: start.codes } : {}),
    ...(start.save ? { start_save: start.save.dir } : {}),
  };
}

/** Which built-in game a build is (`ModBuild.builtInGame`; absent on P+, the first one), or null. */
type BuiltInGame = NonNullable<ModBuild["builtInGame"]> | "pplus";
function builtInGame(build: ModBuild): BuiltInGame | null {
  // A downloaded game of the catalog is `builtIn` too, and neither of these two.
  return build.builtIn && !build.catalogId ? build.builtInGame ?? "pplus" : null;
}

/** A hash key's version and disc part (`buildHashKey`): two games with the same one on the same
 * file have the same disc part. */
const discKeyOf = (hashKey: string) => hashKey.split("|").slice(0, 2).join("|");

/** `matchRoom`'s `discAlone`: the build hash of a disc played alone. */
const discAloneHash = (disc: string) => combineBuildHash({ disc, launcher: null, sd: false });

export class ModsManager {
  private running = false;
  private status: ModRoomStatus | null = null;
  private statusText = "";
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private readonly listeners = new Set<(event: ModsEvent) => void>();
  private readonly hashing = new Map<string, Promise<ModBuild>>();
  /** The progress of each hash running (`ModsState.hashing`). */
  private readonly hashProgress = new Map<string, number | null>();
  private controllers: DolphinControllers = { gc: [], wiimote: [] };
  private lastError: string | null = null;
  private controllersRead = false;
  /** The SD card listings this launcher put on the server (by root), not sent again. */
  private readonly listingsSent = new Set<string>();
  /** The games hashed again at start (rehashChanged), which a join by code waits for. */
  private rehashing: Promise<void> = Promise.resolve();
  /** The last refreshBuiltIn: one runs at a time. */
  private builtInRefresh: Promise<void> = Promise.resolve();
  /** The catalog's games on this computer (dolphin/games), once told; null before. */
  private catalogGames: InstalledGame[] | null = null;
  /** A catalog game's newest release (games.ts `newestRelease`, set by dolphin/games): a mod plays online on it. */
  catalogNewest: ((catalogId: string) => Promise<CatalogNewest | null>) | null = null;
  /** The catalog games Delete locally took off: they leave the list (any other whose files are gone stays, missing). */
  private readonly removedCatalog = new Set<string>();
  /** The game the running room plays. */
  private runningBuildId: string | null = null;
  /** The running Dolphin plays its game offline (`playOffline`), not a room. */
  private offline = false;
  /** The running room is Play's own (a search): `closing` while its other slots are being closed, one at a time
   * (Dolphin reads a single request file: two written at once left one open). */
  private search: {
    closing: boolean;
    asked: { slot: number; at: number };
    /** The account that hosts it, whose public rooms list is read. */
    uid: string | null;
    /** When the public rooms were last asked for, and whether that answer is still to come. */
    listAt: number;
    listing: boolean;
    /** Another search's room it is about to move to, and since when it was listed. */
    seen: { code: string; since: number } | null;
    moving: boolean;
    /** When this search's lobby was last asked to start (a second player came; docs/design/room-lobby.md). */
    startAt?: number;
  } | null = null;
  /** The public Other Games rooms (`GET /v1/rooms`) as the account `uid` sees them: read by the main process, which
   * keeps reading while the launcher's window is hidden behind Dolphin's (the page's list stops then). */
  private listRooms: ((uid: string) => Promise<PublicModRoom[]>) | null = null;
  /** A search that joined (or moved to) another player's room: its own search room if that join fails. */
  private moveBack: { buildId: string; uid: string; at: number } | null = null;
  /** Waiting for Dolphin to close (a search's move). */
  private closedWaiters: Array<() => void> = [];
  /** The room card's listing fetched last (the SD card question's), for the join its answer
   * starts: Dolphin reads it instead of waiting for the players to send the same list. */
  private lastListing: { uid: string; root: string; listing: Uint8Array; at: number } | null = null;

  /** `toolPath` resolves DolphinTool (the bundled Dolphin's, once it is installed). */
  constructor(
    private readonly settings: SettingsManager,
    private readonly dolphin: DolphinManager,
    private readonly toolPath: () => Promise<string>,
    /** The room with this code (its game), or null when there is none. */
    private readonly lookupRoom: (uid: string, code: string) => Promise<PublicModRoom | null> = async () => null,
    /** An SD card's root (DolphinTool sdhash), its chunks' hashes kept in the netplay User folder. */
    private readonly sdHash: SdHashFn = sdCardRoot,
    /** Room cards' listings on the accounts server (sd_listing.ts). */
    private readonly listings: SdListingStore = noListings,
    /** The User folders of the player's own Dolphin, whose Wii saves a game can start from. */
    private readonly ownDolphinFolders: () => string[] = () =>
      ownDolphinUserFolders(process.platform, os.homedir(), process.env),
    /** A game's codes in the code database (room-codes.md), null when it has none. */
    private readonly codeDatabase: (gameId: string) => Promise<string | null> = (gameId) =>
      fetchCodeDatabase(path.join(this.dolphin.netplayUserFolder(), "Cache", "CodeDatabase"), gameId),
    /** Lobbies' saves on the accounts server (room_save.ts). */
    private readonly roomSaves: RoomSaveStore = noRoomSaves,
    /** P+'s empty collect.vff every lobby's save gets (room_save.ts), null when this computer's is not it. */
    private readonly collectVff: (userFolder: string) => Promise<string | null> = emptyCollectVff,
  ) {}

  async joinByCode(options: ModsJoinByCodeOptions): Promise<ModsJoinByCodeResult> {
    const code = normalizeRoomCode(options.code);
    if (!code) {
      throw new Error("Enter the room's code.");
    }
    const room = await this.lookupRoom(options.uid, code);
    if (!room) {
      throw new Error("Room not found.");
    }
    // The player's game on the room's disc (another SD card is synced before the join), by its
    // hash of today's launcher.
    await this.rehashing;
    await this.hashGamesOf(room.build);
    const match = matchRoom(room.build, this.builds(), discAloneHash, this.roomGames()[room.build.hash]);
    const build = match.joinable ? match.build : null;
    if (!build) {
      // A game of the room's with a part that differs is named, not said to be missing (bug
      // report #158: "it says that I don't have any game matching this hash and yet it is the
      // EXACT same game/mod"), as the public rooms' list shows it.
      const closest =
        match.build && match.hasParts
          ? {
              buildId: match.build.id,
              part: match.disc === "wrong" ? ("disc" as const) : ("sd" as const),
              roomHasCard: !!room.build.sd,
            }
          : undefined;
      // Warn: kept in the main.log a bug report sends.
      log.warn(
        `room ${code} (${room.build.name}, ${room.build.discLabel ?? "-"}, card ${
          room.build.sd?.slice(0, 12) ?? "-"
        }): no game plays it${closest ? `; ${match.build!.name}'s ${closest.part} differs` : ""}`,
      );
      return {
        outcome: "no-game",
        name: room.build.name,
        hash: room.build.hash,
        discLabel: room.build.discLabel,
        closest,
        room,
      };
    }
    return await this.join({
      buildId: build.id,
      code,
      uid: options.uid,
      ...(match.discOnly ? { discOnly: true } : {}),
    });
  }

  /**
   * Checks the games that could play the room (of its game ID, or all for a room that names
   * none) before they are matched with it: one still being checked (just added) or never checked
   * (its check failed) has no hash yet, so it never matched. A game checked since its files last
   * changed is not read again.
   */
  private async hashGamesOf(room: ModRoomBuild): Promise<void> {
    const gameId = room.discLabel?.split(" ")[0];
    for (const build of this.builds()) {
      if (gameId && build.gameId && build.gameId !== gameId) {
        continue;
      }
      await this.hashBuild(build.id, { cardRoot: false }).catch((err) => log.warn(`hashing ${build.name}: ${err}`));
    }
  }

  onEvent(listener: (event: ModsEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  getState(): ModsState {
    if (!this.controllersRead) {
      this.controllersRead = true;
      void this.refreshControllers().catch((err) => log.warn(`reading Dolphin's controllers: ${err}`));
    }
    return {
      builds: this.builds(),
      running: this.running,
      status: this.status,
      lastError: this.lastError,
      controller: this.controller(),
      controllers: this.controllers,
      hashing: Object.fromEntries(this.hashProgress),
      runningBuildId: this.running ? this.runningBuildId : null,
      offline: this.running && this.offline,
      discAlone: Object.fromEntries(
        this.builds().flatMap((b) => (b.parts ? [[b.parts.disc, discAloneHash(b.parts.disc)]] : [])),
      ),
      roomGames: this.roomGames(),
      search: this.running && this.search !== null,
    };
  }

  /** The game the player joins each room mod with, by the room's build hash (`setRoomGame`). */
  private roomGames(): Record<string, string> {
    return this.settings.get().modRoomGames ?? {};
  }

  /**
   * The room list's "Joins with" (Sarah's board, 2026-11-01): rooms of the mod whose build hash is
   * `roomHash` join with this game from now on, or with the launcher's own pick again (null).
   */
  async setRoomGame(roomHash: string, buildId: string | null): Promise<void> {
    if (buildId !== null) {
      this.findBuild(buildId);
    }
    const games = { ...this.roomGames() };
    if (buildId === null) {
      delete games[roomHash];
    } else {
      games[roomHash] = buildId;
    }
    await this.settings.updateSetting("modRoomGames", games);
    this.emitState();
  }

  /**
   * What joining a room whose card is `roomRoot` would download with each game (the "Joins with"
   * menu's sizes): the room card's listing fetched once and compared with each game's card, as
   * the SD card question does at a join. A game without a card, or with the room's, is "same".
   */
  async checkRoomCards(options: ModsRoomCardsOptions): Promise<Record<string, ModSdCardCheck>> {
    const toolPath = await this.toolPath();
    const userDir = this.dolphin.netplayUserFolder();
    let listing: Promise<Uint8Array | null> | null = null;
    const fetchListing = () => (listing ??= this.roomListing(options.uid, options.roomRoot));
    const checks: Record<string, ModSdCardCheck> = {};
    for (const id of options.buildIds) {
      const build = this.builds().find((b) => b.id === id);
      if (!build) {
        continue;
      }
      const sdPath = build.sdPath;
      checks[id] = await checkRoomCard({
        ownRoot: sdPath ? build.parts?.sdCard ?? null : null,
        roomRoot: options.roomRoot,
        fetchListing,
        compare: (l) => compareSdListing(toolPath, sdPath!, userDir, l, options.roomRoot),
        log: (message) => log.warn(`${build.name}: ${message}`),
      });
    }
    return checks;
  }

  /**
   * Brawl Online's own Project+ in the list (`ModBuild.builtIn`; playable through Other Games with
   * no setup): the Brawl disc set in Settings with the netplay User folder's P+ netplay launcher and
   * SD card. Play writes our plugin into that one card (install/sd_card_in_place.ts), and a start
   * from here takes it off first, so this plays P+ itself, without our online menus. It comes
   * once P+ is installed and the disc set, follows them when they change, and goes while one is
   * missing (its save stays in its store, named by its hash). A game the player added with the
   * same launcher and card (Add mod folder on the game files folder) becomes it. Run before the
   * state is read (the tab's getState).
   */
  refreshBuiltIn(): Promise<void> {
    this.builtInRefresh = this.builtInRefresh
      .then(() => this.doRefreshBuiltIn("pplus"))
      .catch((err) => log.warn(`Project+ in Other Games: ${err}`))
      .then(() => this.doRefreshBuiltIn("brawl"))
      .catch((err) => log.warn(`Brawl in Other Games: ${err}`))
      .then(() => this.doRefreshCatalogGames())
      .catch((err) => log.warn(`The catalog's games in Other Games: ${err}`))
      .then(() => this.followBrawlDisc())
      .catch((err) => log.warn(`Brawl mods on the Settings disc: ${err}`));
    return this.builtInRefresh;
  }

  /** The Brawl disc set in Settings, once a game on it was checked as NTSC-U Brawl (Rev 1 or 2; the built-in P+ and
   * Brawl are checked at start), else null. */
  private settingsBrawlDisc(): string | null {
    const disc = this.settings.get().settings?.isoPath || null;
    const checked = this.builds().some((b) => samePath(b.discPath, disc) && b.parts?.disc === BRAWL_NTSC_U_DISC);
    return disc && checked ? disc : null;
  }

  /**
   * The player's Brawl mods play on the Brawl disc set in Settings, as the built-in and catalog games do: rooms take
   * NTSC-U Rev 1 and Rev 2 as one disc in any format (BRAWL_NTSC_U_DISC), so a game whose disc was checked as Brawl
   * moves to the Settings one with its hash, and a moved or deleted copy of Brawl breaks none of them. Another disc
   * (another game, a PAL Brawl) stays the player's pick. `checking`: the game whose check runs this (others being
   * checked are left to theirs).
   */
  private async followBrawlDisc(checking?: string): Promise<void> {
    const disc = this.settingsBrawlDisc();
    if (this.running || !disc || !(await isFile(disc))) {
      return;
    }
    const moves = (b: ModBuild) =>
      !b.builtIn &&
      b.parts?.disc === BRAWL_NTSC_U_DISC &&
      !samePath(b.discPath, disc) &&
      (b.id === checking || !this.hashing.has(b.id));
    if (!this.builds().some(moves)) {
      return;
    }
    // Its revision, which rooms show (the disc part is the same).
    const { revision } = await readDiscInfo(await this.toolPath(), disc);
    const builds = this.builds();
    for (const b of builds.filter(moves)) {
      log.info(`${b.name} plays on the Brawl disc set in Settings: ${disc} (was ${b.discPath})`);
    }
    await this.saveBuilds(builds.map((b) => (moves(b) ? { ...b, discPath: disc, revision } : b)));
  }

  /** The catalog's games whose files are on this computer (told at start and after each install, update and
   * delete): each is a game of the list, on the Brawl disc set in Settings. */
  setCatalogGames(games: InstalledGame[], removed?: string): Promise<void> {
    this.catalogGames = games;
    if (removed) {
      this.removedCatalog.add(removed);
    }
    for (const game of games) {
      this.removedCatalog.delete(game.id);
    }
    return this.refreshBuiltIn();
  }

  /**
   * A game the player added that is a catalog game file for file (its card's root and its launcher are the
   * catalog's, as last checked, and neither changed since), with both files still where they were picked: it is
   * that game (games.ts adopt).
   */
  async ownCopyOf(game: { cardRoot?: string; launcherSha256: string | null }): Promise<{
    launcherPath: string | null;
    sdPath: string;
  } | null> {
    for (const b of this.builds()) {
      // A card-only game (launcherSha256 null): one of the player's games of that card alone.
      if (
        b.builtIn ||
        b.catalogId ||
        !!b.launcherPath !== !!game.launcherSha256 ||
        !b.sdPath ||
        !game.cardRoot ||
        b.parts?.sdCard !== game.cardRoot ||
        (b.parts.launcher ?? null) !== game.launcherSha256
      ) {
        continue;
      }
      if (this.hashing.has(b.id) || (b.launcherPath && !(await isFile(b.launcherPath))) || !(await isFile(b.sdPath))) {
        continue;
      }
      // Written to since it was checked (a mod's settings, played offline): not the catalog's card any more.
      if (b.sdHashKey !== (await sdHashKey(b)) || b.hashKey !== (await buildHashKey(b))) {
        continue;
      }
      return { launcherPath: b.launcherPath ?? null, sdPath: b.sdPath };
    }
    return null;
  }

  /**
   * The cards of the player's own games that are the catalog game `game` (its launcher file, or its card as the
   * catalog has it, as last checked), whatever was written to them since: a download of that game copies what they
   * have (games.ts playerCards). Only cards still where they were picked.
   */
  async playerCardsOf(game: { cardRoot?: string; launcherSha256: string | null }): Promise<string[]> {
    const cards: string[] = [];
    for (const b of this.builds()) {
      if (b.builtIn || b.catalogId || !b.sdPath) {
        continue;
      }
      const sameLauncher = !!game.launcherSha256 && b.parts?.launcher === game.launcherSha256;
      const sameCard = !!game.cardRoot && b.parts?.sdCard === game.cardRoot;
      if ((sameLauncher || sameCard) && (await isFile(b.sdPath)) && !cards.includes(b.sdPath)) {
        cards.push(b.sdPath);
      }
    }
    return cards;
  }

  /** The catalog game the running room plays, if it is one. */
  runningCatalogId(): string | null {
    return (this.running && this.builds().find((b) => b.id === this.runningBuildId)?.catalogId) || null;
  }

  /**
   * The downloaded games of the catalog in the list (`ModBuild.catalogId`), as the two built-in games are: on the
   * Settings disc, their files the launcher's own (or the player's own copy of the game, used where it is: that
   * game of theirs becomes the catalog's, its codes and save kept). One Delete locally took off, one whose download
   * did not finish, or all of them while no disc is set, leave the list (their room saves stay in their store, by
   * their hash). One whose files are gone otherwise stays, `missing`, so the page says so and Play downloads it again
   * (the player sees plainly that the folder is gone). A new release has other files: it is checked again.
   */
  private async doRefreshCatalogGames(): Promise<void> {
    const games = this.catalogGames;
    if (this.running || games === null) {
      return;
    }
    const discPath = this.settings.get().settings?.isoPath || null;
    const discReady = !!discPath && (await isFile(discPath));
    const before = this.builds();
    const stays = (b: ModBuild) => {
      if (!b.catalogId) {
        return true;
      }
      const game = games.find((g) => g.id === b.catalogId);
      return discReady && (game ? !game.partial : !this.removedCatalog.has(b.catalogId));
    };
    let builds = before.filter(stays);
    let changed = builds.length !== before.length;
    // Gone: its files (or its whole folder) deleted outside the launcher.
    builds = builds.map((b) => {
      const game = b.catalogId ? games.find((g) => g.id === b.catalogId) : undefined;
      const gone = !!b.catalogId && (!game || !!game.missing);
      if (gone && !b.missing) {
        log.info(`${b.name}'s files are gone: ${b.sdPath ?? b.launcherPath ?? ""}`);
        changed = true;
        return { ...b, missing: true };
      }
      return b;
    });
    const toCheck: ModBuild[] = [];
    for (const game of discReady ? games : []) {
      if (game.partial || game.missing) {
        continue;
      }
      const current = builds.find((b) => b.catalogId === game.id) ?? null;
      // The player's own game whose files these are: it becomes the catalog's game (one row, never edited).
      const adopted = current
        ? null
        : builds.find(
            (b) =>
              !b.builtIn &&
              !b.catalogId &&
              samePath(b.launcherPath ?? null, game.launcherPath) &&
              samePath(b.sdPath ?? null, game.sdPath),
          ) ?? null;
      const base = current ?? adopted;
      if (base && this.hashing.has(base.id)) {
        continue;
      }
      const name = `${game.name} ${game.release}`;
      const filesChanged =
        !base ||
        (!!current && current.catalogRelease !== game.release) ||
        !!base.missing ||
        !samePath(base.discPath, discPath) ||
        !samePath(base.launcherPath ?? null, game.launcherPath) ||
        !samePath(base.sdPath ?? null, game.sdPath);
      if (current && !filesChanged && current.name === name) {
        toCheck.push(current);
        continue;
      }
      if (adopted) {
        log.info(`${adopted.name} is ${name} file for file: it is that game now (${game.sdPath})`);
      }
      const { missing: _missing, ...kept } = base ?? { id: randomUUID(), hash: null, hashKey: null };
      let build: ModBuild = {
        ...kept,
        name,
        autoName: false,
        builtIn: true,
        catalogId: game.id,
        catalogRelease: game.release,
        discPath: discPath!,
        launcherPath: game.launcherPath,
        sdPath: game.sdPath,
        // A card-only game: the catalog's codes on its card (docs/design/sd-only-mods.md).
        ...(game.launcherPath ? {} : { cardCodes: game.cardCodes ?? null }),
      };
      if (filesChanged) {
        build = { ...build, hash: null, parts: null, hashKey: null, sdHashKey: null };
        if (!base || !samePath(base.discPath, discPath)) {
          const info = await readDiscInfo(await this.toolPath(), discPath!);
          build = {
            ...build,
            gameId: info.gameId,
            revision: info.revision,
            gameTitle: info.title,
            platform: info.platform,
            titleId: info.titleId,
          };
        }
      }
      builds = base ? builds.map((b) => (b.id === build.id ? build : b)) : [...builds, build];
      changed = true;
      toCheck.push(build);
      log.info(`${name} is in Other Games${base ? ` (was ${base.name})` : ""}: ${game.launcherPath}`);
    }
    if (changed) {
      await this.saveBuilds(builds);
    }
    for (const build of toCheck) {
      this.checkBuiltIn(build);
    }
  }

  /**
   * One of the built-in games: Brawl Online's own P+ (above), or Brawl itself (`builtInGame`
   * "brawl"): the Brawl disc set in Settings
   * alone, no launcher and no SD card, which plays with Dolphin's Gecko codes (the recommended
   * ones: recommended_codes.json). A disc-only game of Brawl the player added (that file, or
   * another of the same disc once checked) becomes it, with its codes and its save.
   */
  private async doRefreshBuiltIn(kind: BuiltInGame): Promise<void> {
    if (this.running) {
      return;
    }
    const user = this.dolphin.netplayUserFolder();
    const discPath = this.settings.get().settings?.isoPath || null;
    const launcherPath = kind === "pplus" ? path.join(user, "Launcher", PPLUS_NETPLAY_LAUNCHER_DOL) : null;
    const sdPath = kind === "pplus" ? path.join(user, "Wii", "sd.raw") : null;
    const label = kind === "pplus" ? "Project+" : "Brawl";
    const ready =
      !!discPath &&
      (await isFile(discPath)) &&
      (!launcherPath || (await isFile(launcherPath))) &&
      (!sdPath || (await isFile(sdPath)));
    const builds = this.builds();
    const playerGames = builds.filter((b) => !b.builtIn);
    const current =
      builds.find((b) => builtInGame(b) === kind) ??
      (kind === "pplus"
        ? playerGames.find((b) => samePath(b.launcherPath, launcherPath) && samePath(b.sdPath, sdPath))
        : playerGames.find(
            (b) =>
              !b.launcherPath &&
              !b.sdPath &&
              ((!!discPath && samePath(b.discPath, discPath)) || b.parts?.disc === BRAWL_NTSC_U_DISC),
          )) ??
      null;
    if (current && this.hashing.has(current.id)) {
      return;
    }
    if (!ready) {
      if (current?.builtIn) {
        log.info(`${label} leaves Other Games: ${discPath ? "its files are not there" : "no Brawl disc is set"}`);
        await this.saveBuilds(builds.filter((b) => b.id !== current.id));
      }
      return;
    }
    const name = kind === "pplus" ? `Project+ ${PPLUS_RELEASE.version}` : knownDiscName(BRAWL_NTSC_U_DISC) ?? "Brawl";
    const filesChanged =
      !current ||
      !samePath(current.discPath, discPath) ||
      !samePath(current.launcherPath, launcherPath) ||
      !samePath(current.sdPath, sdPath);
    if (current?.builtIn && !filesChanged && current.name === name) {
      this.checkBuiltIn(current);
      return;
    }
    const builtIn = {
      builtIn: true,
      ...(kind === "brawl" ? { builtInGame: kind } : {}),
    } as const;
    let build: ModBuild = current
      ? {
          ...current,
          name,
          autoName: false,
          ...builtIn,
          discPath,
          launcherPath,
          sdPath,
        }
      : {
          id: randomUUID(),
          name,
          autoName: false,
          ...builtIn,
          discPath,
          launcherPath,
          sdPath,
          hash: null,
          hashKey: null,
        };
    if (filesChanged) {
      build = { ...build, hash: null, parts: null, hashKey: null };
      if (!current || !samePath(current.discPath, discPath)) {
        const info = await readDiscInfo(await this.toolPath(), discPath);
        build = {
          ...build,
          gameId: info.gameId,
          revision: info.revision,
          gameTitle: info.title,
          platform: info.platform,
          titleId: info.titleId,
        };
      }
    }
    // First in the list, P+ then Brawl. (Rooms take them last of the games on their disc:
    // room_match.ts.)
    const rest = this.builds().filter((b) => b.id !== build.id);
    const pplus = kind === "brawl" ? rest.filter((b) => builtInGame(b) === "pplus") : [];
    await this.saveBuilds([...pplus, build, ...rest.filter((b) => !pplus.includes(b))]);
    log.info(`${name} is in Other Games${current ? ` (was ${current.name})` : ""}: ${discPath}, ${user}`);
    this.checkBuiltIn(build);
  }

  /** The built-in P+ checked for the room list, as an added game is, unless Dolphin is open (a
   * match would share the disk with the disc's read): then at the next refresh once it closes
   * (the tab asks again), or at its first Host. Unchecked it has no parts, so no room listed it
   * in its "Joins with", and it was checked only by a Host or a Join by code. */
  private checkBuiltIn(build: ModBuild): void {
    if (build.parts || this.hashing.has(build.id) || this.dolphin.isNetplayRunning()) {
      return;
    }
    void this.hashBuild(build.id).catch((err) => log.warn(`hashing ${build.name}: ${err}`));
  }

  /** What the player plays with: their pick, else a Wii Remote if only that is set up in Dolphin. */
  controller(): ModsController {
    return this.settings.get().modsController ?? defaultControllerKind(this.controllers);
  }

  /** The player closed the message saying why the last Dolphin closed (lastError): it stays gone
   * when Home > Other Games is opened again, until another Dolphin closes with one. */
  dismissError(): void {
    if (this.lastError === null) {
      return;
    }
    this.lastError = null;
    this.emitState();
  }

  async refreshControllers(): Promise<void> {
    const next = await readDolphinControllers(this.dolphin.netplayUserFolder());
    if (JSON.stringify(next) !== JSON.stringify(this.controllers)) {
      this.controllers = next;
      this.emitState();
    }
  }

  async setController(controller: ModsController): Promise<void> {
    await this.settings.updateSetting("modsController", controller);
    this.emitState();
    if (this.running) {
      // Dolphin takes it at its next frame (Machine::SetLocalController) and tells the room.
      await writeModRoomRequest(this.dolphin.netplayOnlineDir(), { op: "controller", controller });
    }
  }

  /** Dolphin's Controllers settings: over the room's game, or in a Dolphin of their own (closing
   * them closes it, and the menu reads what they set). */
  async configureControllers(): Promise<void> {
    if (this.running) {
      await writeModRoomRequest(this.dolphin.netplayOnlineDir(), { op: "configure" });
      return;
    }
    if (this.dolphin.isNetplayRunning() && !(await this.dolphin.closeNetplayForOtherGame())) {
      throw new Error(this.dolphin.netplayOpenMessage());
    }
    await this.dolphin.configureDolphin(DolphinLaunchType.NETPLAY, {
      extraArgs: ["--controllers"],
      onClose: () => void this.refreshControllers().catch((err) => log.warn(`reading Dolphin's controllers: ${err}`)),
    });
  }

  builds(): ModBuild[] {
    return this.settings.get().modBuilds ?? [];
  }

  async addBuild(input: ModBuildInput): Promise<ModBuild> {
    const same = this.builds().find(
      (b) =>
        b.discPath === input.discPath &&
        (b.launcherPath ?? null) === (input.launcherPath || null) &&
        (b.sdPath ?? null) === (input.sdPath || null),
    );
    if (same) {
      throw new Error(`You already have this game: ${same.name}.`);
    }
    await assertFile(input.discPath, "disc image");
    await assertFile(input.launcherPath, "launcher");
    await assertFile(input.sdPath, "SD card image");
    const info = await readDiscInfo(await this.toolPath(), input.discPath);
    const base = {
      discPath: input.discPath,
      launcherPath: input.launcherPath || null,
      sdPath: input.sdPath || null,
      gameTitle: info.title,
      parts: null,
    };
    const named = cleanName(input.name, "");
    const build: ModBuild = {
      id: randomUUID(),
      name: named || autoName(base),
      autoName: !named,
      ...base,
      gameId: info.gameId,
      revision: info.revision,
      platform: info.platform,
      titleId: info.titleId,
      // The codeset the player picked on the card; absent: the card's first, found when it is hashed.
      ...(input.cardCodes !== undefined ? { cardCodes: input.cardCodes } : {}),
      hash: null,
      hashKey: null,
    };
    await this.saveBuilds([...this.builds(), build]);
    void this.buildCodes(build.id).catch((err) => log.warn(`codes of ${build.name}: ${err}`));
    // Hashed at once (in the background): a known game or mod gets its name, and Host is quick.
    void this.hashBuild(build.id).catch((err) => {
      log.warn(`hashing ${build.name}: ${err}`);
      // A duplicate was said already ("duplicate"), and the game is gone.
      if (this.builds().some((b) => b.id === build.id)) {
        this.emit({ type: "hashFailed", name: build.name, error: err instanceof Error ? err.message : String(err) });
      }
    });
    return build;
  }

  async inspectFolder(folder: string): Promise<ModFolderParts> {
    return findModParts(folder);
  }

  /** The pencil on a game (its name, disc, launcher or SD card). Changed files are hashed again in
   * the background, as a new game is. */
  async updateBuild(id: string, input: Partial<ModBuildInput>): Promise<ModBuild> {
    const current = this.findBuild(id);
    if (current.builtIn) {
      throw new Error(`${current.name}'s files are Brawl Online's own. Change your Brawl disc in Settings.`);
    }
    const next: ModBuild = { ...current };
    let filesChanged = false;
    for (const key of ["discPath", "launcherPath", "sdPath"] as const) {
      if (input[key] !== undefined && (input[key] || null) !== (current[key] ?? null)) {
        await assertFile(
          input[key] ?? null,
          key === "discPath" ? "disc image" : key === "sdPath" ? "SD card image" : "launcher",
        );
        (next as Record<string, unknown>)[key] = input[key] || null;
        next.hash = null;
        next.parts = null;
        next.hashKey = null;
        filesChanged = true;
      }
    }
    if (!next.discPath) {
      throw new Error("A build needs a disc image.");
    }
    if (filesChanged) {
      // A hash running now is of the old files, and would be taken for the new ones' (hashBuild).
      if (this.hashing.has(id)) {
        throw new Error("This game is still being checked. Change its files when that is done.");
      }
      const same = this.builds().find(
        (b) =>
          b.id !== id &&
          b.discPath === next.discPath &&
          (b.launcherPath ?? null) === (next.launcherPath ?? null) &&
          (b.sdPath ?? null) === (next.sdPath ?? null),
      );
      if (same) {
        throw new Error(`You already have this game: ${same.name}.`);
      }
    }
    if (next.discPath !== current.discPath) {
      const info = await readDiscInfo(await this.toolPath(), next.discPath);
      next.gameId = info.gameId;
      next.revision = info.revision;
      next.gameTitle = info.title;
      next.platform = info.platform;
      next.titleId = info.titleId;
    }
    // The name after the files: an empty one (or an automatic one kept) follows the new files.
    if (input.name !== undefined) {
      const named = cleanName(input.name, "");
      next.name = named || autoName(next);
      next.autoName = !named;
    } else if (next.autoName) {
      next.name = autoName(next);
    }
    // The card's codes: the player's pick, or looked for again on other files (hashBuild).
    if (input.cardCodes !== undefined) {
      if (!sameCardCodeset(input.cardCodes, current.cardCodes)) {
        Object.assign(next, withCardCodes(next, input.cardCodes));
      }
    } else if (filesChanged) {
      delete next.cardCodes;
    }
    await this.saveBuilds(this.builds().map((b) => (b.id === id ? next : b)));
    if (filesChanged) {
      void this.hashBuild(id).catch((err) => {
        log.warn(`hashing ${next.name}: ${err}`);
        if (this.builds().some((b) => b.id === id)) {
          this.emit({ type: "hashFailed", name: next.name, error: err instanceof Error ? err.message : String(err) });
        }
      });
    }
    return next;
  }

  async removeBuild(id: string): Promise<void> {
    const build = this.builds().find((b) => b.id === id);
    if (build?.builtIn) {
      throw new Error(`${build.name} is built into Brawl Online, so it stays in the list.`);
    }
    await this.saveBuilds(this.builds().filter((b) => b.id !== id));
  }

  /**
   * Hashes the build when a part changed since (or it never was); the same promise while it runs. `cardRoot` false:
   * the card's root is not taken again for a downloaded game that plays online (`cardWrittenOnline`), only what
   * matches a room's game.
   */
  hashBuild(id: string, { cardRoot = true }: { cardRoot?: boolean } = {}): Promise<ModBuild> {
    const running = this.hashing.get(id);
    if (running) {
      // A check without the card's root running: the root after it.
      return cardRoot && this.hashingWithoutRoot.has(id) ? running.then(() => this.hashBuild(id)) : running;
    }
    if (!cardRoot) {
      this.hashingWithoutRoot.add(id);
    }
    const job = this.doHash(id, cardRoot).finally(() => {
      this.hashing.delete(id);
      this.hashingWithoutRoot.delete(id);
      if (this.hashProgress.delete(id)) {
        this.emitState();
      }
    });
    this.hashing.set(id, job);
    return job;
  }

  /** The builds being hashed without their card's root (`hashBuild`'s `cardRoot` false). */
  private readonly hashingWithoutRoot = new Set<string>();

  /**
   * A downloaded game that plays online: its one card is written by online play (our plugin and files, the game's
   * own writes; install/sd_card_in_place.ts), so its time changes after each, and its root (an 8 GB card read) is
   * only worth taking for a room of that very game.
   */
  private cardWrittenOnline(build: ModBuild): boolean {
    return !!build.catalogId && !!build.plusFamily && this.dolphin.isDownloadedCard(build.sdPath);
  }

  /**
   * Once per build hash version (settings `modsHashVersion`), at the first start of a launcher
   * with a new one: hashes again, one at a time in the background, every game an older launcher
   * hashed (`buildHashKey`'s version: v3 named a disc by its contents' SHA-1, v4 by its game data,
   * 82db6b5e, v5 a USB Loader GX WBFS by its game data too, bug report #110). Rooms are matched by the stored hash, so without this a game added before the
   * update showed every room of its disc as another disc until the player removed it and added it
   * again. A game that fails then (its files missing: an unplugged drive) is hashed at its next
   * Host or Join, as a game whose files changed always is.
   */
  rehashChanged(): Promise<void> {
    this.logGames();
    if (this.settings.get().modsHashVersion === BUILD_HASH_VERSION) {
      return this.rehashing;
    }
    this.rehashing = (async () => {
      for (const build of this.builds()) {
        if (!build.hash || build.hashKey?.startsWith(`${BUILD_HASH_VERSION}|`)) {
          continue;
        }
        log.info(`${build.name} was hashed by an older launcher (${build.hashKey ?? "-"}): hashing it again`);
        await this.hashBuild(build.id).catch((err) => log.warn(`hashing ${build.name} again: ${err}`));
      }
      await this.settings.updateSetting("modsHashVersion", BUILD_HASH_VERSION);
    })().catch((err) => log.warn(`hashing the games again: ${err}`));
    return this.rehashing;
  }

  /**
   * The build of mm's games table a game is, by its card and boot file (plus_family.ts): how the launcher knows a game
   * the player added is REX or Cobalt, a plugin game (its colour, its queues), though no catalog game took it in.
   */
  private async plusFamilyOf(build: ModBuild): Promise<string | null> {
    if (!build.sdPath) {
      return null;
    }
    try {
      const pplusBoot = this.dolphin.getInstallation(DolphinLaunchType.NETPLAY).netplayLauncherDol;
      return (await identifyPlusFamilyCard(build, pplusBoot))?.build.id ?? null;
    } catch (err) {
      // Never in the way of the hash: the game is then a machine game, as before this check.
      log.warn(`which plugin game ${build.name} is: ${err}`);
      return null;
    }
  }

  /** Once at start, after the games hashed again: which plugin game each game hashed by an older launcher is. */
  async identifyPlusFamilies(): Promise<void> {
    await this.rehashing;
    for (const build of this.builds()) {
      if (build.plusFamily !== undefined || !build.hash || build.missing) {
        continue;
      }
      const plusFamily = await this.plusFamilyOf(build).catch(() => null);
      if (plusFamily) {
        log.info(`${build.name} is ${plusFamily} of the games table`);
      }
      const latest = this.builds().find((b) => b.id === build.id);
      if (latest && latest.plusFamily === undefined) {
        await this.saveBuilds(this.builds().map((b) => (b.id === build.id ? { ...b, plusFamily } : b)));
      }
    }
    this.emitState();
  }

  /** The player's games in the log at start, with their parts: which game a room picked, or why
   * a folder went as a duplicate, can be read from a bug report (2026-11-01: a REX room offered
   * to a REX player as "Start Dolphin with Project+ v3.2.1"). */
  private logGames(): void {
    const short = (hash: string | null | undefined) => (hash ? hash.slice(0, 8) : "-");
    const builds = this.builds();
    log.info(`Other Games: ${builds.length} game(s)`);
    for (const b of builds) {
      log.info(
        `  ${b.name}${b.builtIn ? " (built in)" : ""}: hash ${short(b.hash)}, disc ${short(b.parts?.disc)} ${
          b.discPath
        }, launcher ${short(b.parts?.launcher)} ${b.launcherPath ?? "-"}, SD card ${short(b.parts?.sdCard)} ${
          b.sdPath ?? "-"
        }`,
      );
    }
  }

  async host(options: ModsHostOptions): Promise<void> {
    const build = await this.hashBuild(options.buildId);
    // The game's codes, as the player left them: the room runs them on every machine (room-codes.md).
    const codes = roomCodes(await this.buildCodes(build.id));
    if (codes.length > 0) {
      log.info(`${build.name}'s room runs ${codes.length} code(s): ${codes.map((c) => c.name).join(", ")}`);
    }
    // A lobby (Sarah's board, 2026-12-04, docs/design/room-lobby.md): its game waits for the host's Start, and the
    // members who can boot it start with the host, on inputs only. The codes' keys let them find the codes in their
    // own lists.
    // The save its game starts from, the host's (room_save.ts; bug reports #461, #485): the room lists its key.
    const save = await this.hostSave(build, options.uid ?? null).catch((err) => {
      log.warn(`${build.name}'s room starts with no save: ${err}`);
      return null;
    });
    await this.launch(build, {
      host: true,
      build: { ...roomBuild(build), ...(save?.key ? { save: save.key } : {}) },
      public: options.public,
      controller: await this.launchController(),
      lobby: true,
      ...(codes.length > 0 ? { codes, codeKeys: codes.map(codeKey) } : {}),
      ...(save?.dir ? { start_save: save.dir } : {}),
      ...(save?.store ? { start_save_is_store: true } : {}),
    });
    if (options.search) {
      this.search = {
        closing: true,
        asked: { slot: 0, at: 0 },
        uid: options.uid ?? null,
        listAt: 0,
        listing: false,
        seen: null,
        moving: false,
      };
      this.emitState();
    }
    // While Dolphin boots and opens the room: the card's listing, for joiners whose card differs.
    if (options.uid && build.sdPath) {
      void this.sendListing(options.uid, build).catch((err) =>
        log.warn(`SD card listing of ${build.name} not sent: ${err}`),
      );
    }
  }

  /** Puts the build's SD card listing on the server, once per card per run of the launcher. */
  private async sendListing(uid: string, build: ModBuild): Promise<void> {
    const root = build.parts?.sdCard;
    if (!root || this.listingsSent.has(root) || !build.sdPath) {
      return;
    }
    const started = Date.now();
    const read = await readSdListing(await this.toolPath(), build.sdPath, this.dolphin.netplayUserFolder());
    if (read.root !== root) {
      // The card changed since it was hashed: the room shows the old root, so its listing is no use.
      log.warn(
        `SD card of ${build.name} changed since it was checked (${root.slice(0, 12)} -> ${read.root.slice(0, 12)})`,
      );
      return;
    }
    await this.listings.upload(uid, root, read.listing);
    this.listingsSent.add(root);
    log.info(
      `SD card listing of ${build.name} (${root.slice(0, 12)}, ${(read.listing.byteLength / 1048576).toFixed(
        1,
      )} MB) sent in ${((Date.now() - started) / 1000).toFixed(1)} s`,
    );
  }

  /** What joining room `code` with `build` would download of the room's SD card, and the room's
   * game's name. */
  private async checkCard(
    build: ModBuild,
    code: string,
    uid: string | undefined,
  ): Promise<{ check: ModSdCardCheck; roomName?: string }> {
    if (!build.sdPath || !uid) {
      return { check: { kind: "same" } };
    }
    const room = await this.lookupRoom(uid, code);
    if (!room) {
      throw new Error("Room not found.");
    }
    const roomRoot = room.build.sd ?? "";
    const toolPath = await this.toolPath();
    const userDir = this.dolphin.netplayUserFolder();
    const sdPath = build.sdPath;
    const check = await checkRoomCard({
      ownRoot: build.parts?.sdCard ?? null,
      roomRoot,
      fetchListing: () => this.roomListing(uid, roomRoot),
      compare: (listing) => compareSdListing(toolPath, sdPath, userDir, listing, roomRoot),
      log: (message) => log.warn(message),
    });
    return { check, roomName: room.build.name };
  }

  /** The listing of the room card `root` from the accounts server, or the one fetched last when
   * it is that card's and recent (the question, then the join its answer starts). */
  private async roomListing(uid: string, root: string): Promise<Uint8Array | null> {
    const last = this.lastListing;
    if (last && last.uid === uid && last.root === root && Date.now() - last.at < LISTING_KEEP_MS) {
      return last.listing;
    }
    const listing = await this.listings.fetch(uid, root);
    this.lastListing = listing ? { uid, root, listing, at: Date.now() } : null;
    return listing;
  }

  /**
   * A joiner's room card listing for Dolphin (`sd_listing`; 2026-11-14: SARA#694
   * waited 70 s in a REX room for the players to send the 2.3 MB list at their upload's pace,
   * right after this launcher had fetched the same list for the SD card question): written in the
   * netplay User folder, one file for every join. Dolphin checks it against the room's card root,
   * and asks the players as before when there is none or it does not match. Null: none.
   */
  private async writeRoomListing(build: ModBuild, code: string, uid: string | undefined): Promise<string | null> {
    if (!build.sdPath || !uid) {
      return null;
    }
    try {
      const room = await this.lookupRoom(uid, code);
      const root = room?.build.sd;
      if (!root || root === build.parts?.sdCard) {
        return null;
      }
      const listing = await this.roomListing(uid, root);
      if (!listing) {
        return null;
      }
      const file = path.join(this.dolphin.netplayOnlineDir(), "room-sd-listing.bin");
      await mkdir(path.dirname(file), { recursive: true });
      await writeFile(file, listing);
      return file;
    } catch (err) {
      log.warn(`room ${code}'s SD card listing for Dolphin: ${err}`);
      return null;
    }
  }

  async join(options: ModsJoinOptions): Promise<ModsJoinResult> {
    const code = normalizeRoomCode(options.code);
    if (!code) {
      throw new Error("Enter the room's code.");
    }
    const build = await this.hashBuild(
      options.discOnly ? (await this.discAloneBuild(options.buildId)).id : options.buildId,
    );
    // A card that differs from the room's: the player says yes before Dolphin starts.
    if (!options.sdSync) {
      const { check, roomName } = await this.checkCard(build, code, options.uid);
      if (check.kind !== "same") {
        log.info(
          `room ${code}'s SD card differs from ${build.name}'s: ${
            check.kind === "differs" ? `${check.bytes} bytes, ${check.files} files` : "no listing"
          }`,
        );
        return { outcome: "sd-card", buildId: build.id, code, check, roomName };
      }
    }
    // Brawl Online's own P+ card is never written over: a room's card is for that room only.
    const sdSync = options.sdSync === "overwrite" && build.builtIn ? "yes" : options.sdSync;
    // A lobby this player can boot with the others: nothing of the host's comes to its machine. Anything else loads
    // the host's game (docs/design/room-lobby.md): the player is asked first, unless they just said yes to the
    // host's SD card, whose question says as much.
    const room = options.uid ? await this.lookupRoom(options.uid, code).catch(() => null) : null;
    const start = sdSync ? null : await this.lobbyStart(build, room, options.uid);
    // Play's join of a player waiting is a stranger's room: it never asks to load the host's game (the warning says
    // "never a stranger"). A room gone by now (a game without a card never looked it up), one already started, or one
    // whose codes this player lacks: the caller opens the player's own search room instead.
    if (!start && !options.trustHost && !sdSync && options.search) {
      log.info(`room ${code}: Play cannot start with the player waiting there (${room ? "no lobby start" : "gone"})`);
      throw new Error("Room not found.");
    }
    if (!start && !options.trustHost && !sdSync) {
      log.info(
        `room ${code}: joining would load the host's game (${
          room?.started === false ? "a lobby this game cannot start" : "its game runs"
        }): asking`,
      );
      return {
        outcome: "warning",
        buildId: build.id,
        code,
        hostName: room?.hostName ?? "",
        codes: room?.build.codes ?? [],
        ...(room?.build.name ? { roomName: room.build.name } : {}),
        gameName: build.name,
      };
    }
    const sdListing = sdSync ? await this.writeRoomListing(build, code, options.uid) : null;
    await this.launch(build, {
      join: code,
      build: roomBuild(build),
      controller: await this.launchController(),
      ...(sdSync ? { sd_sync: sdSync } : {}),
      ...(sdListing ? { sd_listing: sdListing } : {}),
      ...(start ? starterArgs(start) : {}),
    });
    if (options.search && options.uid) {
      this.moveBack = { buildId: build.id, uid: options.uid, at: Date.now() };
    }
    return { outcome: "joining" };
  }

  /**
   * What this player boots a lobby's game with, when it can boot it with the others (docs/design/room-lobby.md): the
   * room is a lobby that has not started, plays exactly this game (its build and SD card), and every one of its
   * codes is in this player's own lists (the game's codes, the Codes dialog's lists, then the code database), found
   * by its key. A room whose game starts from the host's save (`build.save`, room_save.ts) needs that save from the
   * server, and for a Brawl game P+'s empty collect.vff here. Null: it cannot, and joining loads the host's game after the start.
   */
  private async lobbyStart(
    build: ModBuild,
    room: PublicModRoom | null,
    uid: string | undefined,
  ): Promise<LobbyStart | null> {
    if (!room || room.started !== false || !build.hash) {
      return null;
    }
    const own = roomBuild(build);
    if (room.build.hash !== build.hash || own.sd === undefined || room.build.sd !== own.sd) {
      return null;
    }
    const names = room.build.codes ?? [];
    if (names.length === 0) {
      return this.withRoomSave(build, room, uid, []);
    }
    const { codes, lists } = await this.codeLists(build.id);
    const local = [...codes.on, ...codes.yours, ...lists.own, ...lists.recommended, ...lists.dolphin];
    const found =
      roomCodesFromLists(names, room.build.codeKeys, local) ??
      roomCodesFromLists(names, room.build.codeKeys, [
        ...local,
        ...(await this.databaseCodes(build.id).catch(() => [])),
      ]);
    if (!found) {
      log.info(`room ${room.code}'s codes are not all in this player's lists: it joins after the start`);
    }
    return found ? this.withRoomSave(build, room, uid, found) : null;
  }

  /** A lobby start on `codes`, with the room's save (`build.save`) unpacked here; without one the game starts with
   * none, as the host's does. Null when the save can't be had. */
  private async withRoomSave(
    build: ModBuild,
    room: PublicModRoom,
    uid: string | undefined,
    codes: RoomCode[],
  ): Promise<LobbyStart | null> {
    const key = room.build.save;
    if (!key) {
      return { codes, save: null };
    }
    try {
      if (!uid) {
        throw new Error("not signed in");
      }
      const user = this.dolphin.netplayUserFolder();
      const brawl = build.platform !== "gamecube" && isBrawlTitle(build.titleId);
      const vff = brawl ? await this.collectVff(user) : null;
      if (brawl && !vff) {
        throw new Error("P+'s empty collect.vff is not in NetplaySave");
      }
      const pack = await this.roomSaves.fetch(uid, key);
      if (!pack) {
        throw new Error("the server does not have it");
      }
      return { codes, save: { dir: await writeStartSave(user, pack, key, vff) } };
    } catch (err) {
      log.warn(`room ${room.code}'s save: ${err}: it joins after the start`);
      return null;
    }
  }

  /**
   * The save the host's lobby starts from (room_save.ts), put on the server for its starters and unpacked here; null
   * for none (the game makes its own). The host's own save of the game: its store (a Wii game's title folder, a
   * GameCube game's memory card), which a catalog game's makers' save starts once; for a Brawl game with none yet, the
   * catalog's, else for the built-in P+ P+'s own (`NetplaySave`), without collect.vff, for which every machine adds
   * P+'s empty one. `store`: the save is the store's as it is (a host who starts alone plays the store itself). With
   * no save anywhere, `key` and `dir` are null and `store` true: the store is empty, so the host's game keeps what it
   * writes there (bug report #725: a GameCube game hosted with others never saved, its card thrown away at the end).
   */
  private async hostSave(
    build: ModBuild,
    uid: string | null,
  ): Promise<{ key: string; dir: string; store: boolean } | { key: null; dir: null; store: true } | null> {
    if (!uid || !build.hash) {
      return null;
    }
    // Reads the disc for a game added before the launcher kept its title.
    const own = await this.saveDataDir(build.id);
    const gamecube = this.findBuild(build.id).platform === "gamecube";
    const brawl = !gamecube && isBrawlTitle(this.findBuild(build.id).titleId);
    if (brawl) {
      await this.seedCatalogSave(build).catch((err) =>
        log.warn(`starting ${build.name}'s save from its catalog's: ${err}`),
      );
    }
    const user = this.dolphin.netplayUserFolder();
    const game = build.catalogId ? this.catalogGames?.find((g) => g.id === build.catalogId) : undefined;
    const sources = brawl
      ? [
          own,
          game?.saveDir,
          builtInGame(build) === "pplus" ? path.join(user, NETPLAY_SAVE_DIR, ...BRAWL_SAVE_DIR) : undefined,
        ]
      : [own];
    for (const source of sources) {
      const packed = source ? await packRoomSave(source, gamecube ? "gamecube" : "wii") : null;
      if (!packed) {
        continue;
      }
      const vff = brawl ? await this.collectVff(user) : null;
      if (brawl && !vff) {
        log.warn(`${build.name}'s room starts with no save: P+'s empty collect.vff is not in NetplaySave`);
        return null;
      }
      const dir = await writeStartSave(user, packed.pack, packed.key, vff);
      // The upload goes on while Dolphin opens the room, so Create room waits for no server (a stalled upload held it
      // until the upload failed, up to its 5 min timeout). A save that never gets there makes the members join after
      // the start, as any save the server lacks (withRoomSave).
      const started = Date.now();
      void this.roomSaves.upload(uid, packed.key, new Uint8Array(packed.pack)).then(
        () => log.info(`${build.name}'s room save is on the server (${Date.now() - started} ms)`),
        (err) =>
          log.warn(`${build.name}'s room save did not reach the server: ${err}: its members join after the start`),
      );
      log.info(`${build.name}'s room starts from the save in ${source} (${packed.pack.length} bytes packed)`);
      return { key: packed.key, dir, store: source === own };
    }
    log.info(`${build.name}'s room starts with no save (none yet): the host's game keeps what it writes`);
    return { key: null, dir: null, store: true };
  }

  /**
   * "Play offline" (Other Games' right-click menu, on any game): the game alone in the netplay Dolphin, no room,
   * nothing online. It plays the save its rooms play (the build's store, as `saveDataDir`): a Wii game's store is its
   * NAND, so it never writes the User folder's NAND, whose Brawl save is P+'s; a GameCube game's card is the store's
   * `GC`.
   */
  async playOffline(id: string): Promise<void> {
    // (no room: the card's root is not needed)
    await this.hashBuild(id, { cardRoot: false });
    // Reads the disc's platform for a game added before the launcher kept it.
    const data = await this.saveDataDir(id);
    const build = this.findBuild(id);
    const store = saveStoreDir(this.dolphin.netplayUserFolder(), build.hash!);
    const offline: ModsOfflineSaves = build.platform === "gamecube" ? { gcCard: data } : { wiiNand: store };
    await mkdir("gcCard" in offline ? offline.gcCard : offline.wiiNand, { recursive: true });
    log.info(`${build.name} offline, its save in ${store}`);
    await this.launch(build, null, offline);
  }

  /** The player's game of `sourceId`'s disc alone, no launcher and no SD card, for a room of the
   * plain disc (room_match.ts `discOnly`): added to the list the first time, with the disc's hash
   * the source already has (the disc is not read again). */
  private async discAloneBuild(sourceId: string): Promise<ModBuild> {
    const source = this.findBuild(sourceId);
    const same = this.builds().find((b) => b.discPath === source.discPath && !b.launcherPath && !b.sdPath);
    if (same) {
      return same;
    }
    const base = { discPath: source.discPath, launcherPath: null, sdPath: null, gameTitle: source.gameTitle ?? null };
    const known = source.parts && source.hashKey?.startsWith(`${BUILD_HASH_VERSION}|`);
    const parts = known ? { disc: source.parts!.disc, launcher: null, sd: false, sdCard: null } : null;
    const build: ModBuild = {
      id: randomUUID(),
      name: autoName({ ...base, parts }),
      autoName: true,
      ...base,
      gameId: source.gameId,
      revision: source.revision,
      platform: source.platform,
      titleId: source.titleId,
      parts,
      hash: parts ? combineBuildHash(parts) : null,
      hashKey: parts ? await buildHashKey(base) : null,
    };
    log.info(`a room plays ${source.name}'s disc alone: added ${build.name} (${build.discPath})`);
    await this.saveBuilds([...this.builds(), build]);
    return build;
  }

  async request(request: ModRoomRequest): Promise<void> {
    if (!this.running) {
      throw new Error("No Brawl Mods room is open.");
    }
    // Dolphin's own SD card question: as join's.
    const builtIn = this.builds().find((b) => b.id === this.runningBuildId)?.builtIn;
    const keepCard = request.op === "sd-sync" && request.choice === "overwrite" && builtIn;
    await writeModRoomRequest(this.dolphin.netplayOnlineDir(), keepCard ? { op: "sd-sync", choice: "yes" } : request);
  }

  /** The game's codes, and the Codes dialog's lists: the player's own Dolphins' (Brawl Online's and
   * their own), the recommended ones, and Dolphin's for the game (room-codes.md). */
  async codeLists(id: string): Promise<{ codes: ModBuildCodes; lists: ModCodeLists }> {
    const codes = await this.buildCodes(id);
    const build = this.findBuild(id);
    if (!build.gameId || build.launcherPath) {
      return { codes, lists: { own: [], ownFiles: [], recommended: [], dolphin: [] } };
    }
    const own = await ownDolphinCodes(this.codeFolders(), build.gameId, build.revision);
    const dolphin = dolphinCodes(build.gameId, build.revision);
    return { codes, lists: codeLists(own, dolphin, codes.yours, recommendedCodes(build.gameId, build.revision)) };
  }

  /** Keeps the game's codes, checked (cleanCodes): its next room runs the ones on. Not while its
   * room is open: that room's games already run the codes it started with. */
  async setCodes(id: string, codes: ModBuildCodes): Promise<ModBuildCodes> {
    const build = this.findBuild(id);
    if (build.launcherPath) {
      throw new Error(`${build.name} runs its own codes.`);
    }
    if (this.running && this.runningBuildId === id) {
      throw new Error("Leave the room to change its codes.");
    }
    const kept = build.codes ?? { on: [], yours: [] };
    const checked = cleanCodes(codes);
    // Changed by hand: a launcher with other recommended codes leaves them as they are from now on.
    const same = JSON.stringify([checked.on, checked.yours]) === JSON.stringify([kept.on, kept.yours]);
    const clean: ModBuildCodes = {
      ...checked,
      changed: same ? kept.changed : true,
      ...(kept.recommended ? { recommended: kept.recommended } : {}),
    };
    await this.saveBuilds(this.builds().map((b) => (b.id === id ? { ...b, codes: clean } : b)));
    return clean;
  }

  /** The code database's codes for the game (none for a game it doesn't have). */
  async databaseCodes(id: string): Promise<ModCode[]> {
    const build = this.findBuild(id);
    if (!build.gameId || build.launcherPath) {
      return [];
    }
    const text = await this.codeDatabase(build.gameId);
    return text ? parseDatabaseCodes(text) : [];
  }

  /** Every game's codes looked at once (in the background at start): a game added before codes
   * starts with the ones on in the player's own Dolphin, and one whose codes the player never
   * changed takes this launcher's recommended ones, so its Codes button shows them. */
  async seedCodes(): Promise<void> {
    for (const build of this.builds()) {
      if (!build.launcherPath && build.gameId) {
        await this.buildCodes(build.id).catch((err) => log.warn(`codes of ${build.name}: ${err}`));
      }
    }
  }

  /** Brawl Online's Dolphin (the netplay User folder), then the player's own. */
  private codeFolders(): string[] {
    return [this.dolphin.netplayUserFolder(), ...this.ownDolphinFolders()];
  }

  /** The game's codes; the first time, the ones on in the player's own Dolphins and the recommended
   * ones (kept from then); this launcher's recommended ones while the player never changed them. */
  private async buildCodes(id: string): Promise<ModBuildCodes> {
    const build = this.findBuild(id);
    // A mod booted by its launcher (P+'s too) has its own Gecko code handler where Dolphin's goes:
    // its codes are the mod's. (The built-in Brawl is its disc alone: it runs room codes.)
    if (build.launcherPath) {
      return { on: [], yours: [] };
    }
    const recommended = build.gameId ? recommendedCodes(build.gameId, build.revision) : [];
    if (build.codes) {
      const codes = updateRecommended(build.codes, recommended);
      if (codes !== build.codes) {
        log.info(`${build.name} takes the recommended codes: ${codes.on.map((c) => c.name).join(", ") || "none"}`);
        await this.saveBuilds(this.builds().map((b) => (b.id === id ? { ...b, codes } : b)));
      }
      return codes;
    }
    if (!build.gameId) {
      return { on: [], yours: [] };
    }
    // Not for Brawl: its inis hold an old P+ netplay setup's codes, which no mod's room wants.
    const brawl = isBrawlGameId(build.gameId);
    const none = { codes: [], enabled: new Set<string>(), disabled: new Set<string>() };
    const codes = startingCodes(
      brawl ? none : await ownDolphinCodes(this.codeFolders(), build.gameId, build.revision),
      brawl ? none : dolphinCodes(build.gameId, build.revision),
      recommended,
    );
    if (codes.on.length > 0) {
      log.info(`${build.name} starts with the codes: ${codes.on.map((c) => `${c.name} (${c.source})`).join(", ")}`);
    }
    const latest = this.builds().find((b) => b.id === id);
    if (latest && !latest.codes) {
      await this.saveBuilds(this.builds().map((b) => (b.id === id ? { ...b, codes } : b)));
    }
    return latest?.codes ?? codes;
  }

  /** The game as it is now (a Brawl mod on the Settings disc first) and its files that are no longer where the
   * player picked them: Play opens its edit window on them (2026-12-02: a moved disc only said so in a line over
   * the page). */
  async checkFiles(id: string): Promise<ModBuildFiles> {
    await this.followBrawlDisc().catch((err) => log.warn(`Brawl mods on the Settings disc: ${err}`));
    const build = this.findBuild(id);
    const files: [ModBuildFile, string | null][] = [
      ["disc", build.discPath],
      ["launcher", build.launcherPath],
      ["sd", build.sdPath],
    ];
    const missing = await Promise.all(files.map(async ([kind, file]) => (file && !(await isFile(file)) ? kind : null)));
    return { build, missing: missing.filter((kind): kind is ModBuildFile => kind !== null) };
  }

  /** The game's save in rooms: null for a game not hashed yet (its store is named by its hash). A
   * GameCube game's is its memory card's saves (`gc_save.ts`). */
  /** The codesets on an SD card for the game on `discPath` (the Add a game dialog's codes line). */
  async cardCodesets(sdPath: string, discPath: string): Promise<CardCodeset[]> {
    const known = this.builds().find((b) => samePath(b.discPath, discPath) && b.gameId);
    const gameId = known ? known.gameId : (await readDiscInfo(await this.toolPath(), discPath)).gameId;
    return readCardCodesets(sdPath, gameId);
  }

  async saveInfo(id: string): Promise<ModSaveInfo | null> {
    const build = this.findBuild(id);
    if (!build.hash) {
      return null;
    }
    const folder = await this.saveDataDir(id);
    if (build.platform === "gamecube") {
      return summarizeGcSave(folder);
    }
    const save = await summarizeSave(folder);
    // (saveDataDir may have read the title ID just now.)
    const current = this.findBuild(id);
    // A mod's own Dolphin first: a portable one (Cobalt's) is not where Dolphin keeps its User
    // folder, and its save is the one the player set the mod's rules in (a Discord report,
    // 2026-11-02, Cobalt: "it had no items and fs off but when i run it with brawl online it had
    // fs meter still", after removing and adding the game again, which keeps its save).
    const near = await this.saveNearBuild(current).catch(() => null);
    const own = near
      ? { ...(await summarizeSave(near)), near: true }
      : await findOwnDolphinSave(this.ownDolphinFolders(), current.titleId!).catch(() => null);
    return { ...save, ownDolphin: own && !(await sameSave(own.folder, folder)) ? own : null };
  }

  /** The save's folder, made if it is not there yet (an empty one plays as no save). */
  async saveFolder(id: string): Promise<string> {
    const folder = await this.saveDataDir(id);
    await mkdir(folder, { recursive: true });
    return folder;
  }

  async importSave(id: string, source: string): Promise<ModSaveImportResult> {
    // A room's game writes its save back when it closes, over an import made meanwhile.
    if (this.running) {
      throw new Error("Close the room first: its game saves when it closes, and would undo the import.");
    }
    const folder = await this.saveDataDir(id);
    const build = this.findBuild(id);
    const result =
      build.platform === "gamecube"
        ? await importGcSave({
            source,
            gameId: build.gameId!,
            userFolder: this.dolphin.netplayUserFolder(),
            buildHash: build.hash!,
          })
        : await importSave({
            source,
            titleId: build.titleId!,
            userFolder: this.dolphin.netplayUserFolder(),
            buildHash: build.hash!,
          });
    log.info(
      `Imported a save of ${build.name} (${result.save.files} files) into ${folder}` +
        (result.backup ? `; the one before is in ${result.backup}` : ""),
    );
    return result;
  }

  /** The build's save folder in its store: a Wii game's `title/<hi>/<lo>/data`, a GameCube game's
   * memory card (`GC`, its `.gci` files). The disc's title ID (Wii) or game ID (GameCube) is read
   * from its header for a game added before the launcher kept it. */
  private async saveDataDir(id: string): Promise<string> {
    let build = this.findBuild(id);
    if (!build.hash) {
      throw new Error(`${build.name} is still being checked. Try again when that is done.`);
    }
    if (build.platform === "gamecube" ? !build.gameId : !build.titleId) {
      const info = await readDiscInfo(await this.toolPath(), build.discPath);
      build = { ...this.findBuild(id), gameId: info.gameId, titleId: info.titleId, platform: info.platform };
      await this.saveBuilds(this.builds().map((b) => (b.id === id ? build : b)));
    }
    if (build.platform === "gamecube") {
      return gcSaveDir(this.dolphin.netplayUserFolder(), build.hash!);
    }
    return titleDataDir(saveStoreDir(this.dolphin.netplayUserFolder(), build.hash!), build.titleId!);
  }

  /** The controller to start with, from Dolphin's settings as they are now. */
  private async launchController(): Promise<ModsController> {
    await this.refreshControllers().catch((err) => log.warn(`reading Dolphin's controllers: ${err}`));
    return this.controller();
  }

  private findBuild(id: string): ModBuild {
    const build = this.builds().find((b) => b.id === id);
    if (!build) {
      throw new Error("That build is gone.");
    }
    return build;
  }

  private async saveBuilds(builds: ModBuild[]): Promise<void> {
    await this.settings.updateSetting("modBuilds", builds);
    this.emitState();
  }

  private async doHash(id: string, withCardRoot = true): Promise<ModBuild> {
    await this.followBrawlDisc(id).catch((err) => log.warn(`Brawl mods on the Settings disc: ${err}`));
    let build = this.findBuild(id);
    await assertBuildFile(build, build.discPath, "game file");
    await assertBuildFile(build, build.launcherPath, "launcher file");
    await assertBuildFile(build, build.sdPath, "SD card image");
    if (build.revision === undefined) {
      // A game added before rooms named the disc's revision ("RSBE01 Rev 1"): its header again.
      const info = await readDiscInfo(await this.toolPath(), build.discPath);
      build = { ...this.findBuild(id), revision: info.revision };
      await this.saveBuilds(this.builds().map((b) => (b.id === id ? build : b)));
    }
    if (build.cardCodes === undefined && build.sdPath && !build.launcherPath && isCardCodesGame(build.gameId)) {
      // A mod that is only an SD card: the codes on it, the first codeset (docs/design/sd-only-mods.md).
      const sets = await readCardCodesets(build.sdPath, build.gameId).catch((err) => {
        log.warn(`looking for codes on ${build.name}'s SD card: ${err}`);
        return null;
      });
      if (sets) {
        log.info(`${build.name}'s SD card: ${sets.length ? sets.map((s) => s.gct).join(", ") : "no codes"}`);
        build = withCardCodes(this.findBuild(id), sets[0] ?? null);
        await this.saveBuilds(this.builds().map((b) => (b.id === id ? build : b)));
      }
    }
    const key = await buildHashKey(build);
    const sdKey = await sdHashKey(build);
    const sdCurrent = !build.sdPath || (build.parts?.sdCard != null && build.sdHashKey === sdKey);
    if (build.hash && build.hashKey === key) {
      if (sdCurrent) {
        return build;
      }
      // A card online play writes, checked for something other than a room of it: as it is.
      if (!withCardRoot && build.parts?.sdCard != null && this.cardWrittenOnline(build)) {
        return build;
      }
      // Only the SD card changed (or was never checked): its root, not the disc's hash again.
      const sdCard = await this.cardRoot(id, build.sdPath!, (done, total) =>
        this.setHashProgress(id, total > 0 ? done / total : 0),
      );
      const latest = this.findBuild(id);
      if ((await sdHashKey(latest)) !== sdKey || latest.hashKey !== key || !latest.parts) {
        return latest;
      }
      const updated: ModBuild = { ...latest, parts: { ...latest.parts, sdCard }, sdHashKey: sdKey };
      await this.saveBuilds(this.builds().map((b) => (b.id === id ? updated : b)));
      return updated;
    }
    const tool = await this.toolPath();
    // Until the disc's check reports (DolphinTool's SHA-1 of a compressed GameCube disc reports
    // nothing), the bar has no share.
    let discReports = false;
    const discSize = (await stat(build.discPath)).size;
    const progress = throttleProgress((done, total) => {
      this.setHashProgress(id, !discReports && done < discSize ? null : total > 0 ? done / total : 0);
    }, 200);
    const started = Date.now();
    log.info(
      `Hashing ${build.name}: ${build.discPath}, ${build.launcherPath ?? "no launcher"}, ${
        build.sdPath ?? "no SD card"
      }`,
    );
    // Another game on the same disc file, checked as it is now (the built-in P+ and Brawl are on
    // the Settings disc): its disc part, not the whole disc read again. One being checked is
    // waited for (the two built-in games are checked at once at the launcher's first start), if it
    // started before this one: two never wait for each other.
    const sameDisc = () => this.builds().filter((b) => b.id !== id && samePath(b.discPath, build.discPath));
    const order = [...this.hashing.keys()];
    const before = new Set(order.slice(0, Math.max(0, order.indexOf(id))));
    await Promise.all(
      sameDisc()
        .filter((b) => before.has(b.id))
        .map((b) => this.hashing.get(b.id)?.catch(() => null)),
    );
    const knownDisc = sameDisc().find((b) => b.parts?.disc && b.hashKey && discKeyOf(b.hashKey) === discKeyOf(key))
      ?.parts?.disc;
    if (knownDisc) {
      log.info(`${build.name}'s disc is the one checked for another game: ${knownDisc.slice(0, 8)}`);
    }
    const parts = await computeBuildParts(
      build,
      (disc, onDisc) =>
        knownDisc
          ? Promise.resolve(knownDisc)
          : discIdentity(tool, disc, (done, of) => {
              discReports = true;
              onDisc?.(done, of);
            }),
      progress,
    );
    // The SD card's root, which rooms compare (docs/design/brawl-mods.md §6.5).
    parts.sdCard = build.sdPath
      ? await this.cardRoot(id, build.sdPath, (done, total) => this.setHashProgress(id, total > 0 ? done / total : 0))
      : null;
    log.info(
      `Hashed ${build.name} in ${((Date.now() - started) / 1000).toFixed(1)} s: disc ${parts.disc.slice(
        0,
        8,
      )}, launcher ${parts.launcher?.slice(0, 8) ?? "-"}, SD card ${parts.sdCard?.slice(0, 8) ?? "-"}`,
    );
    // The card's codes are the build's latest pick (not a file: the pick may change without a hash).
    const codes = cardCodesKey(this.findBuild(id));
    if (codes) {
      parts.codes = codes;
    }
    const hash = combineBuildHash(parts);
    // The build may have been edited meanwhile: keep the newest, with this hash if its parts are the same.
    const latest = this.findBuild(id);
    let updated: ModBuild = latest;
    if ((await buildHashKey(latest)) === key) {
      // The same files as a game already in the list (another copy, an ISO and an RVZ of one
      // disc): this one goes again. Not one with another SD card: the build hash leaves the card
      // out, but rooms tell games by it, and a mod's second folder with the player's own card
      // (other music, other settings) is a game of its own (2026-11-01: a player's own P+ folder
      // went as Brawl Online's P+, taking its settings).
      const twin = this.builds().find(
        (b) => b.id !== id && b.hash === hash && (b.sdPath ? b.parts?.sdCard ?? null : null) === parts.sdCard,
      );
      // Not a game hashed before (by an older launcher: rehashChanged): two of the player's games
      // that are now one disc (Brawl Rev 1 and Rev 2) both stay, as they were added. Nor Brawl
      // Online's own P+, which stays beside a copy of it the player added from elsewhere.
      if (twin && !latest.hash && !latest.builtIn) {
        await this.saveBuilds(this.builds().filter((b) => b.id !== id));
        this.emit({ type: "duplicate", name: twin.name });
        throw new Error(`You already have this game: ${twin.name}.`);
      }
      updated = { ...latest, hash, parts, hashKey: key, sdHashKey: sdKey, plusFamily: await this.plusFamilyOf(latest) };
      if (updated.autoName) {
        updated.name = autoName(updated);
      }
      // Hashed again by a newer launcher (its disc part changed): its save follows its hash.
      if (latest.hash && latest.hash !== hash) {
        const moved = await moveSaveStore(this.dolphin.netplayUserFolder(), latest.hash, hash).catch((err) => {
          log.warn(`moving the save of ${latest.name} to its new hash: ${err}`);
          return false;
        });
        if (moved) {
          log.info(
            `The save of ${latest.name} moved with its hash ${latest.hash.slice(0, 16)} -> ${hash.slice(0, 16)}`,
          );
        }
      }
    }
    await this.saveBuilds(this.builds().map((b) => (b.id === id ? updated : b)));
    if (updated.hash && updated.hash !== latest.hash) {
      await this.importSaveNearBuild(updated).catch((err) => log.warn(`importing the save of ${updated.name}: ${err}`));
    }
    return updated;
  }

  /**
   * A Wii game with no save in its store yet starts from the one in the Dolphin folder its
   * launcher or SD card is in, when there is one: the save the player has played the mod with
   * (bug report #144), and a plain disc the one in the player's own Dolphin (bug report #193).
   * Without it the room's game made a new save, its rules and unlocks the game's defaults. A store with a save is left alone, as is any game while a room runs (its
   * game writes its save back when it closes).
   */
  private async importSaveNearBuild(build: ModBuild): Promise<void> {
    if (build.platform !== "wii" || !build.titleId || !build.hash || this.running) {
      return;
    }
    const userFolder = this.dolphin.netplayUserFolder();
    if ((await summarizeSave(titleDataDir(saveStoreDir(userFolder, build.hash), build.titleId))).files > 0) {
      return;
    }
    let source = await this.saveNearBuild(build);
    // Else a plain disc's save in the player's own Dolphin (bug report #193). Not for Brawl, whose
    // save there is mostly a P+ card's (name tags, controls), which no build starts from.
    if (!source && !build.launcherPath && !build.sdPath && !isBrawlGameId(titleGameId(build.titleId))) {
      source = (await findOwnDolphinSave(this.ownDolphinFolders(), build.titleId))?.folder ?? null;
    }
    if (!source || this.inNetplayUser(source)) {
      return;
    }
    const result = await importSave({ source, titleId: build.titleId, userFolder, buildHash: build.hash });
    log.warn(`${build.name} starts from the save in its Dolphin folder: ${source} (${result.save.files} files)`);
  }

  /**
   * A catalog game's save store starts from the catalog's save of it, its makers' own (their rules: items off), once
   * (`CATALOG_SAVE_MARK`). Before the catalog had saves a game's first room made a new save with Brawl's own rules
   * (so items were on), so a store's save from before is replaced too, once, and kept in SaveBackups. The player's
   * own copy of a game (`own`) keeps the save it came with (`importSaveNearBuild`); the catalog's goes in only when
   * its store has none.
   */
  private async seedCatalogSave(build: ModBuild): Promise<void> {
    const game = build.catalogId ? this.catalogGames?.find((g) => g.id === build.catalogId) : undefined;
    if (!game?.saveDir || !build.hash || !build.titleId || build.platform !== "wii") {
      return;
    }
    const userFolder = this.dolphin.netplayUserFolder();
    const store = saveStoreDir(userFolder, build.hash);
    const mark = path.join(store, CATALOG_SAVE_MARK);
    if (await isFile(mark)) {
      return;
    }
    const current = await summarizeSave(titleDataDir(store, build.titleId));
    if (game.own && current.files > 0) {
      log.info(`${build.name} keeps the save of the player's own copy (${current.files} files)`);
    } else {
      const result = await importSave({
        source: game.saveDir,
        titleId: build.titleId,
        userFolder,
        buildHash: build.hash,
      });
      log.warn(
        `${build.name} starts from its catalog's save (${result.save.files} files)` +
          (result.backup ? `; the save it had is in ${result.backup}` : ""),
      );
    }
    await mkdir(store, { recursive: true });
    await writeFile(mark, `${game.id}\n`, "utf8");
  }

  /** The save in the Dolphin folder the build's launcher or SD card is in (`findDolphinSaveNear`),
   * null for none. Not P+'s own save (a card in the netplay User folder): no build starts from it
   * (template_saves.ts). */
  private async saveNearBuild(build: ModBuild): Promise<string | null> {
    if (build.platform === "gamecube" || !build.titleId) {
      return null;
    }
    const source = await findDolphinSaveNear([build.launcherPath, build.sdPath], build.titleId);
    return source && !this.inNetplayUser(source) ? source : null;
  }

  private inNetplayUser(file: string): boolean {
    const fromUser = path.relative(this.dolphin.netplayUserFolder(), file);
    return !(fromUser.startsWith("..") || path.isAbsolute(fromUser));
  }

  /** The SD card's root (DolphinTool sdhash), its hashes cached in the netplay User folder. */
  private async cardRoot(
    id: string,
    sdPath: string,
    onProgress: (done: number, total: number) => void,
  ): Promise<string> {
    const started = Date.now();
    const root = await this.sdHash(await this.toolPath(), sdPath, this.dolphin.netplayUserFolder(), onProgress);
    log.info(
      `SD card of ${this.findBuild(id).name}: ${root.slice(0, 12)} in ${((Date.now() - started) / 1000).toFixed(1)} s`,
    );
    return root;
  }

  private async launch(build: ModBuild, room: ModsRoomArg | null, offline?: ModsOfflineSaves): Promise<void> {
    if (this.running) {
      throw new Error("Dolphin is already open. Close it first.");
    }
    // An open Dolphin without a game (Play's, or Configure's) closes first.
    if (this.dolphin.isNetplayRunning() && !(await this.dolphin.closeNetplayForOtherGame())) {
      throw new Error(this.dolphin.netplayOpenMessage());
    }
    await this.seedCatalogSave(build).catch((err) =>
      log.warn(`starting ${build.name}'s save from its catalog's: ${err}`),
    );
    // Lobbies' start saves from before (no Dolphin of this launcher runs now).
    await clearStartSaves(this.dolphin.netplayUserFolder(), room?.start_save ?? null).catch(() => undefined);
    await this.dolphin.launchModsDolphin(build, room, () => this.onDolphinClosed(), offline);
    this.running = true;
    this.offline = room === null;
    this.runningBuildId = build.id;
    this.search = null;
    this.lastError = null;
    this.status = null;
    this.statusText = "";
    // Offline there is no room file to read.
    if (room) {
      this.startPolling();
    }
    this.emitState();
  }

  private async onDolphinClosed(): Promise<void> {
    // Dolphin closes itself when a join fails before any game was shared: the reason is in the
    // room file it wrote last (perhaps after the last poll).
    const last = await readModRoomStatus(this.dolphin.netplayOnlineDir()).catch(() => null);
    const status = last ?? this.status;
    this.lastError = status?.error || (status?.session?.phase === "error" ? status.session.error : "") || null;
    this.running = false;
    this.offline = false;
    this.status = null;
    this.statusText = "";
    this.search = null;
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
      this.pollTimer = null;
    }
    const waiters = this.closedWaiters;
    this.closedWaiters = [];
    waiters.forEach((resolve) => resolve());
    this.emitState();
    // A search that moved to a room that was gone by then: its own room again, so the player stays in the search.
    const back = this.moveBack;
    this.moveBack = null;
    if (back && this.lastError && Date.now() - back.at < SEARCH_MOVE_BACK_MS) {
      log.info(`the search's move failed (${this.lastError}): opening its own room again`);
      void this.host({ buildId: back.buildId, public: true, uid: back.uid, search: true }).catch((err) =>
        log.warn(`the search's room could not be opened again: ${err}`),
      );
    }
  }

  /**
   * A search's room moves to another search's room of the same game (search_room.ts searchMoveTarget): only when
   * that room is still there with a seat free and is exactly this game (its build and card), so the join asks
   * nothing; then this room is left and that one joined. A join that fails opens this player's room again.
   */
  async moveSearch(options: { buildId: string; code: string; uid: string }): Promise<void> {
    if (!this.running || !this.search || this.search.closing || this.runningBuildId !== options.buildId) {
      return;
    }
    const build = this.findBuild(options.buildId);
    const room = await this.lookupRoom(options.uid, options.code).catch(() => null);
    const sd = build.sdPath ? build.parts?.sdCard ?? null : "";
    if (
      !room ||
      !build.hash ||
      sd === null ||
      room.build.hash !== build.hash ||
      (room.build.sd ?? null) !== sd ||
      room.players >= room.open
    ) {
      return;
    }
    // Only into a lobby it boots with the other player (docs/design/room-lobby.md): a move asks nothing.
    const start = await this.lobbyStart(build, room, options.uid);
    if (!start || !this.running || !this.search) {
      return;
    }
    log.info(`the search's room ${this.status?.room?.code ?? "?"} moves to ${room.code}, another search's`);
    const closed = new Promise<void>((resolve) => {
      this.closedWaiters.push(resolve);
      setTimeout(resolve, SEARCH_LEAVE_MS);
    });
    await writeModRoomRequest(this.dolphin.netplayOnlineDir(), { op: "leave" });
    await closed;
    if (this.running) {
      throw new Error("Dolphin did not close.");
    }
    this.moveBack = { buildId: build.id, uid: options.uid, at: Date.now() };
    await this.launch(build, {
      join: room.code,
      build: roomBuild(build),
      controller: await this.launchController(),
      ...starterArgs(start),
    });
  }

  /** Where the public rooms are read from (dolphin/mods/setup.ts: the accounts server). */
  setRoomList(list: (uid: string) => Promise<PublicModRoom[]>): void {
    this.listRooms = list;
  }

  /**
   * Two searches waiting alone, each in its own room of the very same game, become one room: while this search's room
   * is alone with its slots closed, the public rooms are read every few seconds, and once another search's room of
   * exactly its game has been listed a few seconds, the one of the two with the later code moves (search_room.ts
   * searchMoveTarget). Never a room of the player's own (one their Dolphin left behind, still listed).
   */
  private findSearchToJoin(): void {
    const search = this.search;
    const room = this.status?.room;
    const build = this.builds().find((b) => b.id === this.runningBuildId);
    if (!search || search.closing || search.moving || search.listing || !search.uid || !this.listRooms) {
      return;
    }
    if (!room || room.you !== room.host || !build?.hash || !build.parts || room.build.hash !== build.hash) {
      return;
    }
    const sd = build.sdPath ? build.parts.sdCard : "";
    const now = Date.now();
    if (sd === null || sd === undefined || now - search.listAt < SEARCH_LIST_MS) {
      return;
    }
    const own: SearchRoom = {
      code: room.code,
      build: { hash: build.hash, disc: build.parts.disc, sd },
      players: room.slots.filter((s) => s.player).length,
      open: room.slots.filter((s) => s.open).length,
    };
    search.listAt = now;
    search.listing = true;
    const uid = search.uid;
    void this.listRooms(uid)
      .then((rooms) => {
        if (this.search !== search) {
          return;
        }
        const target = searchMoveTarget(
          own,
          rooms.filter((r) => r.hostUid !== uid),
        );
        if (!target) {
          search.seen = null;
          return;
        }
        if (search.seen?.code !== target.code) {
          search.seen = { code: target.code, since: Date.now() };
          return;
        }
        if (Date.now() - search.seen.since >= SEARCH_MOVE_AFTER_MS) {
          search.moving = true;
          void this.moveSearch({ buildId: build.id, code: target.code, uid })
            .catch((err) => log.warn(`the search's room could not move to ${target.code}: ${err}`))
            .finally(() => {
              if (this.search === search) {
                search.moving = false;
                search.seen = null;
              }
            });
        }
      })
      .catch((err) => log.warn(`reading the public rooms for the search: ${err}`))
      .finally(() => {
        search.listing = false;
      });
  }

  /** A search's lobby starts once a second player is in it (docs/design/room-lobby.md): asked again every few
   * seconds until the room says it started. */
  private startSearchLobby(): void {
    const room = this.status?.room;
    const search = this.search;
    if (!search || !room || room.you !== room.host || !room.lobby || room.started !== false) {
      return;
    }
    const now = Date.now();
    if (room.slots.filter((s) => s.player).length < 2 || now - (search.startAt ?? 0) < SEARCH_SLOT_RETRY_MS) {
      return;
    }
    search.startAt = now;
    log.info(`the search's lobby ${room.code} has two players: starting it`);
    void writeModRoomRequest(this.dolphin.netplayOnlineDir(), { op: "start" }).catch((err) =>
      log.warn(`starting the search's lobby: ${err}`),
    );
  }

  /** A search's room: its next slot to close, asked once the last one shows closed (or after a while). */
  private closeSearchSlots(): void {
    const room = this.status?.room;
    const search = this.search;
    if (!search?.closing || !room) {
      return;
    }
    const [slot] = searchRoomSlotsToClose(room);
    if (slot === undefined) {
      search.closing = false;
      this.emitState();
      return;
    }
    const now = Date.now();
    if (search.asked.slot === slot && now - search.asked.at < SEARCH_SLOT_RETRY_MS) {
      return;
    }
    search.asked = { slot, at: now };
    void writeModRoomRequest(this.dolphin.netplayOnlineDir(), { op: "slot", slot, open: false }).catch((err) =>
      log.warn(`closing the search room's slot ${slot}: ${err}`),
    );
  }

  private startPolling(): void {
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
    }
    const dir = this.dolphin.netplayOnlineDir();
    this.pollTimer = setInterval(() => {
      void readModRoomStatus(dir)
        .then((status) => {
          const text = status ? JSON.stringify({ ...status, updatedAt: "" }) : "";
          if (!this.running) {
            return;
          }
          if (text !== this.statusText) {
            this.statusText = text;
            this.status = status;
            if (status?.room) {
              // In a room: a move's join went through.
              this.moveBack = null;
            }
            this.emitState();
          }
          this.closeSearchSlots();
          this.startSearchLobby();
          this.findSearchToJoin();
        })
        .catch((err) => log.warn(`reading the room file: ${err}`));
    }, POLL_MS);
  }

  private setHashProgress(id: string, fraction: number | null): void {
    const first = !this.hashProgress.has(id);
    this.hashProgress.set(id, fraction);
    if (first) {
      this.emitState();
    }
    this.emit({ type: "hashProgress", progress: { id, fraction } });
  }

  private emitState(): void {
    this.emit({ type: "state", state: this.getState() });
  }

  private emit(event: ModsEvent): void {
    for (const listener of this.listeners) {
      try {
        listener(event);
      } catch (err) {
        log.error(err);
      }
    }
  }
}
