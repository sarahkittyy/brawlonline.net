// Built-in games (docs/design/play-anything.md): what the catalog offers, what is on this computer, and the one
// download that gets a game or brings it up to date.
//
// A game lives in `<games>/<id>/`: `installed.json` (what release its files are), `launcher/<the launcher's own
// name>`, `sd.raw`, and `save/data/` (the catalog's save of it, its makers' own, when the catalog has one). `installed.json` is written with `complete: false` before its files are touched and
// `complete: true` after, so a download that stopped (a cancel, a crash, the power) is seen as one and carried on.
// A game the player added themselves that is a catalog game file for file is that game, used where its files are
// (`own` in `installed.json`): nothing is downloaded or copied (Sarah's board, 2026-12-02: "if a player adds a mod
// manually, and it's exactly identical to a built-in mod, it should be used and take its row").
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from "crypto";
import { copyFile, mkdir, readdir, readFile, rename, rm, stat, writeFile } from "fs/promises";
import path from "path";
import zlib from "zlib";

import { extractLargeEntry, extractRemoteEntries, openRemoteZip, readableMethod } from "../brawlback/remote_zip";
import type { CardCodeset } from "../mods/types";
import { parseCatalog, parseCatalogIcons } from "./catalog";
import type { PackIndex, PackProgress, RangeFetch } from "./pack";
import { assembleCard, httpRangeFetch, parseIndex, plainCardIndex } from "./pack";
import type {
  CatalogGame,
  CatalogIcon,
  CatalogSource,
  GameEntry,
  GameJob,
  GamesState,
  InstalledGame,
  StoreFile,
} from "./types";

export const GAMES_FOLDER = "games";
const INSTALLED_NAME = "installed.json";
const SAVE_FOLDER = "save";
const CATALOG_CACHE_NAME = "catalog.json";
/** A catalog read less than this long ago is not read again by a plain look. */
const CATALOG_FRESH_MS = 60_000;
const CATALOG_TIMEOUT_MS = 15_000;
/** A makers' download that stops is opened again and goes on, this many times, while each try gets further. */
const SOURCE_TRIES = 3;

/** Where a game's files come from: one of its makers' downloads, or our store. */
type Route = { kind: "source"; source: CatalogSource } | { kind: "store" };

const host = (url: string) => {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
};
const describeRoute = (route: Route) => (route.kind === "store" ? "our store" : host(route.source.url));

const isFile = (file: string) =>
  stat(file).then(
    (s) => s.isFile(),
    () => false,
  );
const isDirectory = (dir: string) =>
  stat(dir).then(
    (s) => s.isDirectory(),
    () => false,
  );

async function sha256File(file: string): Promise<string | null> {
  try {
    return createHash("sha256")
      .update(await readFile(file))
      .digest("hex");
  } catch {
    return null;
  }
}

export class GamesError extends Error {}
export class GamesCancelled extends GamesError {
  constructor() {
    super("Cancelled.");
  }
}

type InstalledRecord = {
  id: string;
  name: string;
  release: string;
  /** null: a mod that is only an SD card, its codes from the card (`cardCodes`, docs/design/sd-only-mods.md). */
  launcherName: string | null;
  cardRoot?: string;
  cardCodes?: CardCodeset;
  complete: boolean;
  /** The player's own copy of the game, used where it is: its two files (its card alone, for a card-only game). */
  own?: { launcherPath: string | null; sdPath: string };
  /** The SHA-256 of the catalog's save whose files are in `save/data/`. */
  save?: string;
};

export type GamesOptions = {
  /** `<game files>/games`. It can move with the game files: asked for each time. */
  root: () => string;
  catalogUrl: string;
  fetch?: typeof fetch;
  /** Fetches a stretch of a pack; tests give their own. */
  fetchRange?: RangeFetch;
  /** Free bytes on the disk `folder` is on; null when it can't be told. */
  freeBytes?: (folder: string) => Promise<number | null>;
  log?: (message: string) => void;
  onChange?: (state: GamesState) => void;
  /** After a game was installed, updated or removed: the games on this computer (`removed`: the one Delete locally
   * took off). */
  onInstalled?: (games: InstalledGame[], removed?: string) => void | Promise<void>;
  /** A copy of the game the player added themselves, file for file (its card's root and its launcher the
   * catalog's), that is still on this computer: used as the game where it is. */
  ownCopy?: (game: CatalogGame) => Promise<{ launcherPath: string | null; sdPath: string } | null>;
  now?: () => number;
};

export class Games {
  private catalog: CatalogGame[] | null = null;
  private icons: CatalogIcon[] = [];
  private catalogAt = 0;
  private catalogOk = false;
  private job: GameJob | null = null;
  private abort: AbortController | null = null;
  private running: Promise<unknown> = Promise.resolve();
  private error: GamesState["error"] = null;
  private lastEmit = 0;

  constructor(private readonly options: GamesOptions) {}

  private get fetchFn(): typeof fetch {
    return this.options.fetch ?? fetch;
  }
  private log(message: string): void {
    this.options.log?.(message);
  }
  private now(): number {
    return (this.options.now ?? Date.now)();
  }
  folder(id: string): string {
    return path.join(this.options.root(), id);
  }

  /** The catalog: read again when `refresh` or when the last read is old; the last good one when it can't be. */
  private async readCatalog(refresh: boolean): Promise<CatalogGame[]> {
    if (this.catalog && !refresh && this.now() - this.catalogAt < CATALOG_FRESH_MS) {
      return this.catalog;
    }
    const cache = path.join(this.options.root(), CATALOG_CACHE_NAME);
    try {
      const response = await this.fetchFn(this.options.catalogUrl, {
        signal: AbortSignal.timeout(CATALOG_TIMEOUT_MS),
        cache: "no-store",
      });
      if (!response.ok) {
        throw new Error(`HTTP ${response.status}`);
      }
      const text = await response.text();
      this.catalog = parseCatalog(text, this.options.catalogUrl);
      this.icons = parseCatalogIcons(text, this.options.catalogUrl);
      this.catalogOk = true;
      await mkdir(this.options.root(), { recursive: true });
      await writeFile(cache, JSON.stringify({ url: this.options.catalogUrl, text }));
    } catch (err) {
      this.catalogOk = false;
      if (!this.catalog) {
        // The catalog as last read, so the games already here still have their names and pictures.
        try {
          const kept = JSON.parse(await readFile(cache, "utf8")) as { url: string; text: string };
          this.catalog = parseCatalog(kept.text, kept.url);
          this.icons = parseCatalogIcons(kept.text, kept.url);
        } catch {
          this.catalog = [];
        }
      }
      this.log(`the list of games could not be read from ${this.options.catalogUrl}: ${err}`);
    }
    this.catalogAt = this.now();
    return this.catalog;
  }

  private async record(id: string): Promise<InstalledRecord | null> {
    try {
      const v = JSON.parse(await readFile(path.join(this.folder(id), INSTALLED_NAME), "utf8")) as InstalledRecord;
      return typeof v.release === "string" && (typeof v.launcherName === "string" || v.launcherName === null)
        ? v
        : null;
    } catch {
      return null;
    }
  }

  /** A game's files: the player's own copy's, else under `<games>/<id>/`. */
  private filesOf(id: string, record: InstalledRecord): { launcherPath: string | null; sdPath: string } {
    return record.own
      ? { launcherPath: record.own.launcherPath, sdPath: record.own.sdPath }
      : this.paths(id, record.launcherName);
  }

  /** Whether a whole game's two files are there. */
  private async filesHere(id: string, record: InstalledRecord): Promise<boolean> {
    const files = this.filesOf(id, record);
    return (!files.launcherPath || (await isFile(files.launcherPath))) && (await isFile(files.sdPath));
  }

  /** The catalog's save of the game, as a NAND title's `data` folder. */
  private saveDir(id: string): string {
    return path.join(this.folder(id), SAVE_FOLDER, "data");
  }

  private paths(id: string, launcherName: string | null): { launcherPath: string | null; sdPath: string } {
    return {
      launcherPath: launcherName ? path.join(this.folder(id), "launcher", launcherName) : null,
      sdPath: path.join(this.folder(id), "sd.raw"),
    };
  }

  /** The games whose files are whole on this computer (also ones the catalog no longer lists), the ones whose
   * files are gone (`missing`), and the ones whose download did not finish (`partial`). */
  async installed(): Promise<InstalledGame[]> {
    let ids: string[] = [];
    try {
      ids = (await readdir(this.options.root(), { withFileTypes: true }))
        .filter((d) => d.isDirectory())
        .map((d) => d.name);
    } catch {
      return [];
    }
    const games: InstalledGame[] = [];
    for (const id of ids.sort()) {
      const record = await this.record(id);
      if (record?.complete) {
        games.push({
          id,
          name: record.name,
          release: record.release,
          ...this.filesOf(id, record),
          ...(record.cardRoot ? { cardRoot: record.cardRoot } : {}),
          ...(record.cardCodes ? { cardCodes: record.cardCodes } : {}),
          ...(record.own ? { own: true } : {}),
          ...(record.save && (await isDirectory(this.saveDir(id))) ? { saveDir: this.saveDir(id) } : {}),
          ...((await this.filesHere(id, record)) ? {} : { missing: true }),
        });
      } else if (record) {
        games.push({ id, name: record.name, release: record.release, ...this.filesOf(id, record), partial: true });
      }
    }
    return games;
  }

  async state({ refresh = false }: { refresh?: boolean } = {}): Promise<GamesState> {
    const catalog = await this.readCatalog(refresh);
    const games: GameEntry[] = [];
    for (const game of catalog) {
      const record = await this.record(game.id);
      const missing = !!record?.complete && !(await this.filesHere(game.id, record));
      games.push({
        game,
        status:
          !record?.complete || missing ? "notInstalled" : record.release === game.release ? "installed" : "update",
        ...(record?.complete && !missing ? { installedRelease: record.release } : {}),
        ...(missing ? { missing: true } : {}),
      });
    }
    return {
      catalog: this.catalogOk ? "ready" : "unreachable",
      coversUrl: new URL("covers/", this.options.catalogUrl).toString(),
      icons: this.icons,
      games,
      job: this.job,
      error: this.error,
    };
  }

  private async emit(force = true): Promise<void> {
    // Progress comes in many times a second: the page hears of it a few times a second.
    if (!force && this.now() - this.lastEmit < 200) {
      return;
    }
    this.lastEmit = this.now();
    this.options.onChange?.(await this.state());
  }

  /** Stops the download running; its files stay for the next try to go on from. */
  cancel(): void {
    this.abort?.abort(new GamesCancelled());
  }

  /** Whether a download runs (for this game, or any). */
  busy(id?: string): boolean {
    return this.job !== null && (id === undefined || this.job.id === id);
  }

  /**
   * Gets the game, or updates it to the catalog's release; resolves once its files are whole. One download runs at
   * a time: a second call waits its turn. The catalog is read again first, so an install is never of an old release.
   */
  install(id: string): Promise<GamesState> {
    const run = this.running.then(
      () => this.doInstall(id),
      () => this.doInstall(id),
    );
    this.running = run.catch(() => undefined);
    return run;
  }

  private async doInstall(id: string): Promise<GamesState> {
    const catalog = await this.readCatalog(true);
    const game = catalog.find((g) => g.id === id);
    if (!game) {
      throw new GamesError("This game is not in the list of games any more.");
    }
    const record = await this.record(id);
    const here = !!record?.complete && (await this.filesHere(id, record));
    if (here && record!.release === game.release) {
      // Installed by a launcher from before saves (or before the catalog had this one).
      if (await this.fetchSave(game)) {
        await this.options.onInstalled?.(await this.installed());
      }
      return this.state();
    }
    // The player's own copy of this very release: the game, where it is.
    if (!here && (await this.adopt(game))) {
      return this.state();
    }
    this.abort = new AbortController();
    const signal = this.abort.signal;
    this.error = null;
    this.job = { id, phase: "check", done: 0, total: game.card.bytes };
    await this.emit();
    const started = this.now();
    try {
      const folder = this.folder(id);
      const launcherName = game.launcher?.name ?? null;
      const { launcherPath, sdPath } = this.paths(id, launcherName);
      await mkdir(path.dirname(launcherPath ?? sdPath), { recursive: true });
      const next: InstalledRecord = {
        id,
        name: game.name,
        release: game.release,
        launcherName,
        ...(game.card.root ? { cardRoot: game.card.root } : {}),
        ...(game.cardCodes ? { cardCodes: game.cardCodes } : {}),
        complete: false,
      };
      await writeFile(path.join(folder, INSTALLED_NAME), JSON.stringify(next, null, 2));
      // An older release's launcher file under another name goes.
      if (record?.launcherName && record.launcherName !== launcherName) {
        await rm(path.join(folder, "launcher", record.launcherName), { force: true });
      }
      const fetchRange = this.options.fetchRange ?? httpRangeFetch(this.fetchFn);
      const indexFile = await fetchRange(game.card.index.url, 0, game.card.index.bytes - 1, signal);
      if (createHash("sha256").update(indexFile).digest("hex") !== game.card.index.sha256) {
        throw new GamesError("The game's file list is not what the list of games says.");
      }
      const index = parseIndex(indexFile);
      if (index.cardBytes !== game.card.bytes) {
        throw new GamesError("The game's file list is not what the list of games says.");
      }
      // An older release that was the player's own copy: its card is where this one starts from (copied in; their
      // files are left as they are).
      await this.seedFromOwn(game, record, sdPath);
      // A card here already (an older release, or a download that stopped): our store first, which fetches only the
      // chunks that differ (Sarah's board, 2026-12-02: "definitely need to download card diffs"), where a makers'
      // download is the whole card again. Else its makers' downloads first, our store last. A failure goes on to
      // the next one; only the last one's reaches the player.
      const store: Route[] =
        (!game.launcher || game.launcher.url) && game.card.parts.length > 0 ? [{ kind: "store" }] : [];
      const sources = (game.sources ?? []).map((source): Route => ({ kind: "source", source }));
      // A makers' card file is fetched chunk by chunk as our pack is, so it goes first either way.
      const routes: Route[] = (await isFile(sdPath))
        ? [
            ...sources.filter((r) => r.kind === "source" && r.source.kind === "card"),
            ...store,
            ...sources.filter((r) => r.kind === "source" && r.source.kind !== "card"),
          ]
        : [...sources, ...store];
      const sameRelease = record?.release === game.release;
      for (let i = 0; i < routes.length; i++) {
        const route = routes[i];
        try {
          const fetched =
            route.kind === "store"
              ? await this.fromStore(game, index, game.card.parts, { launcherPath, sdPath, fetchRange, signal })
              : route.source.kind === "card"
              ? await this.fromStore(game, plainCardIndex(index), [route.source], {
                  launcherPath,
                  sdPath,
                  fetchRange,
                  signal,
                })
              : await this.fromSource(game, route.source, index, { launcherPath, sdPath, sameRelease, signal });
          this.log(
            `${game.name} ${game.release} is ${record?.complete ? `updated from ${record.release}` : "installed"} ` +
              `from ${describeRoute(route)}: ${fetched} bytes downloaded, ` +
              `${Math.round((this.now() - started) / 1000)} s`,
          );
          break;
        } catch (err) {
          if (signal.aborted || i === routes.length - 1) {
            throw err;
          }
          this.log(
            `${game.name} ${game.release}: the download from ${describeRoute(route)} failed (${err}); ` +
              `trying ${describeRoute(routes[i + 1])}`,
          );
        }
      }
      // What a makers' download left beside the card when our store finished it instead.
      for (const leftover of [
        `${sdPath}.packed`,
        `${sdPath}.part`,
        ...(launcherPath ? [`${launcherPath}.part`] : []),
      ]) {
        await rm(leftover, { force: true });
      }
      await writeFile(path.join(folder, INSTALLED_NAME), JSON.stringify({ ...next, complete: true }, null, 2));
      await this.fetchSave(game, signal);
    } catch (err) {
      const cancelled = signal.aborted;
      this.error = cancelled ? null : { id, message: err instanceof Error ? err.message : String(err) };
      this.log(`${game.name} ${game.release}: the download ${cancelled ? "was cancelled" : `failed: ${err}`}`);
      this.job = null;
      this.abort = null;
      // Its files are no game to play now (an update that stopped has written over part of the older release).
      await this.options.onInstalled?.(await this.installed());
      await this.emit();
      throw cancelled ? new GamesCancelled() : err instanceof Error ? err : new GamesError(String(err));
    }
    this.job = null;
    this.abort = null;
    await this.options.onInstalled?.(await this.installed());
    await this.emit();
    return this.state();
  }

  private setJob(id: string, progress: PackProgress | Omit<GameJob, "id">): void {
    this.job = { ...progress, id };
    void this.emit(false);
  }

  /**
   * The player's own copy of the game's release, used as the game where its files are: its launcher file and its
   * card's size checked here (its card's root by the games manager). True when it was taken.
   */
  private async adopt(game: CatalogGame): Promise<boolean> {
    const copy = this.options.ownCopy ? await this.options.ownCopy(game).catch(() => null) : null;
    if (!copy) {
      return false;
    }
    const cardBytes = await stat(copy.sdPath).then(
      (s) => s.size,
      () => -1,
    );
    const launcherSame = game.launcher
      ? !!copy.launcherPath && (await sha256File(copy.launcherPath)) === game.launcher.sha256
      : !copy.launcherPath;
    if (cardBytes !== game.card.bytes || !launcherSame) {
      return false;
    }
    const record: InstalledRecord = {
      id: game.id,
      name: game.name,
      release: game.release,
      launcherName: copy.launcherPath ? path.basename(copy.launcherPath) : null,
      ...(game.card.root ? { cardRoot: game.card.root } : {}),
      ...(game.cardCodes ? { cardCodes: game.cardCodes } : {}),
      complete: true,
      own: { launcherPath: copy.launcherPath, sdPath: copy.sdPath },
    };
    await mkdir(this.folder(game.id), { recursive: true });
    await writeFile(path.join(this.folder(game.id), INSTALLED_NAME), JSON.stringify(record, null, 2));
    await this.fetchSave(game);
    this.error = null;
    this.log(`${game.name} ${game.release} is the player's own copy at ${copy.sdPath}: used where it is`);
    await this.options.onInstalled?.(await this.installed());
    await this.emit();
    return true;
  }

  /**
   * The games the player added that are a catalog game file for file, taken as those games (`adopt`): each game of
   * the catalog that is not on this computer, or whose files are gone. Runs between downloads.
   */
  adoptOwnCopies(): Promise<void> {
    const run = this.running.then(async () => {
      for (const game of await this.readCatalog(false)) {
        const record = await this.record(game.id);
        if (!(record?.complete && (await this.filesHere(game.id, record)))) {
          await this.adopt(game);
        }
      }
    });
    this.running = run.catch(() => undefined);
    return run;
  }

  /**
   * The catalog's saves of the games on this computer that do not have theirs (installed by a launcher from before
   * saves, or before the catalog had one). Runs between downloads.
   */
  fetchSaves(): Promise<void> {
    const run = this.running.then(async () => {
      let fetched = false;
      for (const game of await this.readCatalog(false)) {
        fetched = (await this.fetchSave(game)) || fetched;
      }
      if (fetched) {
        await this.options.onInstalled?.(await this.installed());
      }
    });
    this.running = run.catch(() => undefined);
    return run;
  }

  /**
   * The catalog's save of an installed game (`CatalogSave`) into `save/data/`, unless the one there is it; true when
   * it was fetched. One that can't be had is logged and left out: the game plays without it (its rooms' first save is
   * then the game's own), and the next start tries again. Only a cancel throws.
   */
  private async fetchSave(game: CatalogGame, signal?: AbortSignal): Promise<boolean> {
    const save = game.save;
    const record = await this.record(game.id);
    const dir = this.saveDir(game.id);
    if (!save || !record?.complete || (record.save === save.sha256 && (await isDirectory(dir)))) {
      return false;
    }
    const staging = `${dir}.part`;
    try {
      const fetchRange = this.options.fetchRange ?? httpRangeFetch(this.fetchFn);
      const packed = await fetchRange(save.url, 0, save.bytes - 1, signal);
      if (createHash("sha256").update(packed).digest("hex") !== save.sha256) {
        throw new GamesError("the save is not what the list of games says");
      }
      const total = save.files.reduce((n, f) => n + f.bytes, 0);
      const raw = zlib.inflateRawSync(packed, { maxOutputLength: Math.max(1, total) });
      if (raw.length !== total) {
        throw new GamesError("the save is not what the list of games says");
      }
      await rm(staging, { recursive: true, force: true });
      await mkdir(staging, { recursive: true });
      let at = 0;
      for (const file of save.files) {
        await writeFile(path.join(staging, file.name), raw.subarray(at, at + file.bytes));
        at += file.bytes;
      }
      await rm(dir, { recursive: true, force: true });
      await rename(staging, dir);
      await writeFile(
        path.join(this.folder(game.id), INSTALLED_NAME),
        JSON.stringify({ ...record, save: save.sha256 }, null, 2),
      );
      this.log(`${game.name} ${game.release}: its save (${save.files.length} files) is in ${dir}`);
      return true;
    } catch (err) {
      await rm(staging, { recursive: true, force: true }).catch(() => undefined);
      if (signal?.aborted) {
        throw err;
      }
      this.log(`${game.name} ${game.release}: its save could not be downloaded (${err})`);
      return false;
    }
  }

  /** An update of a game that was the player's own copy: their card copied in as the one the new release's
   * download starts from (only its chunks that differ are fetched). */
  private async seedFromOwn(game: CatalogGame, record: InstalledRecord | null, sdPath: string): Promise<void> {
    const own = record?.own?.sdPath;
    if (!own || (await isFile(sdPath)) || !(await isFile(own))) {
      return;
    }
    const bytes = (await stat(own)).size;
    await this.ensureSpace(path.dirname(sdPath), Math.max(bytes, game.card.bytes), game);
    try {
      await copyFile(own, `${sdPath}.part`);
      await rename(`${sdPath}.part`, sdPath);
      this.log(`${game.name}: the update starts from the player's own copy at ${own}`);
    } catch (err) {
      await rm(`${sdPath}.part`, { force: true });
      this.log(`${game.name}: the player's own copy at ${own} could not be copied (${err})`);
    }
  }

  /**
   * The game's files from our store: the launcher file, then the card made from the pack (what the card already
   * holds right is kept). Resolves with the bytes downloaded.
   */
  private async fromStore(
    game: CatalogGame,
    index: PackIndex,
    parts: readonly StoreFile[],
    opts: { launcherPath: string | null; sdPath: string; fetchRange: RangeFetch; signal: AbortSignal },
  ): Promise<number> {
    const { launcherPath, sdPath, fetchRange, signal } = opts;
    // Room for the card before its first byte: its whole size for a first install, nothing more for an update.
    const have = await stat(sdPath).then(
      (s) => s.size,
      () => 0,
    );
    await this.ensureSpace(path.dirname(sdPath), Math.max(0, game.card.bytes - have), game);
    let fetched = 0;
    // A card-only game has no launcher file (docs/design/sd-only-mods.md).
    if (game.launcher && launcherPath && (await sha256File(launcherPath)) !== game.launcher.sha256) {
      const launcher = await fetchRange(game.launcher.url!, 0, game.launcher.bytes - 1, signal);
      if (createHash("sha256").update(launcher).digest("hex") !== game.launcher.sha256) {
        throw new GamesError("The game's launcher file is not what the list of games says.");
      }
      await writeFile(launcherPath, launcher);
      fetched += launcher.length;
    }
    const result = await assembleCard({
      file: sdPath,
      index,
      parts,
      fetchRange,
      signal,
      onProgress: (p) => this.setJob(game.id, p),
    });
    return fetched + result.fetchedBytes;
  }

  /**
   * The game's files from one of its makers' downloads: the two entries out of their archive by Range requests,
   * the card checked against our index chunk by chunk. Resolves with the bytes downloaded.
   */
  private async fromSource(
    game: CatalogGame,
    source: Extract<CatalogSource, { kind: "zip" }>,
    index: PackIndex,
    opts: { launcherPath: string | null; sdPath: string; sameRelease: boolean; signal: AbortSignal },
  ): Promise<number> {
    const { sdPath, signal } = opts;
    // Makers' downloads are of games with a launcher (a card-only game's card is ours, its homebrew taken off).
    const launcher = game.launcher;
    const launcherPath = opts.launcherPath;
    if (!launcher || !launcherPath) {
      throw new GamesError("This game has no download of its makers.");
    }
    const where = host(source.url);
    const packedFile = `${sdPath}.packed`;
    const packedHave = () =>
      stat(packedFile).then(
        (s) => s.size,
        () => 0,
      );
    let fetched = 0;
    // The card of an install of this release that stopped after the card was whole.
    const cardReady =
      opts.sameRelease &&
      (await stat(sdPath).then(
        (s) => s.size === game.card.bytes,
        () => false,
      )) &&
      (await this.cardMatches(game, index, sdPath, signal));
    for (let attempt = 1; ; attempt++) {
      const before = await packedHave();
      try {
        const zip = await openRemoteZip(source.url, { fetch: this.fetchFn, signal });
        if (zip.size !== source.bytes) {
          throw new GamesError(`The download at ${where} has changed since the list of games was written.`);
        }
        const launcherEntry = zip.entries.find((e) => e.name === source.launcherEntry);
        const cardEntry = zip.entries.find((e) => e.name === source.cardEntry);
        if (
          !launcherEntry ||
          !cardEntry ||
          launcherEntry.size !== launcher.bytes ||
          cardEntry.size !== game.card.bytes ||
          !readableMethod(launcherEntry.method) ||
          !readableMethod(cardEntry.method)
        ) {
          throw new GamesError(`The download at ${where} is not the one the list of games names.`);
        }
        if ((await sha256File(launcherPath)) !== launcher.sha256) {
          await extractRemoteEntries(zip, [{ entry: launcherEntry, file: launcherPath }], {
            fetch: this.fetchFn,
            signal,
          });
          fetched += launcherEntry.compressedSize;
          if ((await sha256File(launcherPath)) !== launcher.sha256) {
            await rm(launcherPath, { force: true });
            throw new GamesError("The game's launcher file is not what the list of games says.");
          }
        }
        if (cardReady) {
          return fetched;
        }
        // The packed card and the card it unpacks to are both on the disk for a while.
        await this.ensureSpace(
          path.dirname(sdPath),
          Math.max(0, cardEntry.compressedSize - before) + game.card.bytes,
          game,
        );
        await extractLargeEntry(zip, cardEntry, sdPath, packedFile, {
          fetch: this.fetchFn,
          signal,
          onProgress: (phase, done, total) => this.setJob(game.id, { phase, done, total }),
        });
        fetched += cardEntry.compressedSize - before;
        break;
      } catch (err) {
        // A download that stopped on the way is opened again (a release asset's signed address does not last
        // long) and goes on, as long as each try gets further.
        const after = await packedHave();
        if (signal.aborted || err instanceof GamesError || attempt >= SOURCE_TRIES || after <= before) {
          throw err;
        }
        fetched += after - before;
        this.log(`${game.name}: the download from ${where} stopped (${err}); going on`);
      }
    }
    if (!(await this.cardMatches(game, index, sdPath, signal))) {
      throw new GamesError(`The download at ${where} is not the one the list of games names.`);
    }
    return fetched;
  }

  /** Whether the card at `sdPath` is the index's, chunk by chunk (nothing is fetched; it is only read). */
  private async cardMatches(
    game: CatalogGame,
    index: PackIndex,
    sdPath: string,
    signal: AbortSignal,
  ): Promise<boolean> {
    try {
      const result = await assembleCard({
        file: sdPath,
        index,
        parts: [],
        fetchRange: () => Promise.reject(new GamesError("Nothing is fetched here.")),
        signal,
        onProgress: (p) => {
          if (p.phase === "check") {
            this.setJob(game.id, p);
          }
        },
      });
      return result.writtenChunks === 0;
    } catch (err) {
      if (signal.aborted) {
        throw err;
      }
      return false;
    }
  }

  /** Room for `needBytes` more (and some to spare) on the disk `folder` is on. */
  private async ensureSpace(folder: string, needBytes: number, game: CatalogGame): Promise<void> {
    const need = needBytes + 64 * 1024 * 1024;
    const free = (await this.options.freeBytes?.(folder)) ?? null;
    if (free !== null && free < need) {
      const gb = (n: number) => (n / 1024 ** 3).toFixed(1);
      throw new GamesError(`Not enough disk space for ${game.name}: it needs ${gb(need)} GB, ${gb(free)} GB are free.`);
    }
  }

  /** Deletes the game's files. Its room saves are the games manager's, by its hash: they stay. */
  async remove(id: string): Promise<void> {
    if (this.busy(id)) {
      this.cancel();
      await this.running;
    }
    if (!/^[a-z0-9][a-z0-9-]*$/.test(id)) {
      throw new GamesError("Not a game.");
    }
    // The player's own copy that was the game: its two files go too (Delete locally deletes the game's files), not
    // the rest of the folder they are in.
    const own = (await this.record(id))?.own;
    if (own) {
      if (own.launcherPath) {
        await rm(own.launcherPath, { force: true });
      }
      await rm(own.sdPath, { force: true });
    }
    await rm(this.folder(id), { recursive: true, force: true });
    this.log(`${id}: its files were deleted from this computer${own ? ` (the player's copy at ${own.sdPath})` : ""}`);
    await this.options.onInstalled?.(await this.installed(), id);
    await this.emit();
  }
}
