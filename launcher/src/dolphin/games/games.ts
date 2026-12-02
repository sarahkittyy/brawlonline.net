// Built-in games (docs/design/play-anything.md): what the catalog offers, what is on this computer, and the one
// download that gets a game or brings it up to date.
//
// A game lives in `<games>/<id>/`: `installed.json` (what release its files are), `launcher/<the launcher's own
// name>` and `sd.raw`. `installed.json` is written with `complete: false` before its files are touched and
// `complete: true` after, so a download that stopped (a cancel, a crash, the power) is seen as one and carried on.
//
// SPDX-License-Identifier: GPL-3.0-or-later

import { createHash } from "crypto";
import { copyFile, mkdir, readdir, readFile, rename, rm, stat, writeFile } from "fs/promises";
import path from "path";

import { extractLargeEntry, extractRemoteEntries, openRemoteZip, readableMethod } from "../brawlback/remote_zip";
import { parseCatalog, parseCatalogIcons } from "./catalog";
import type { PackIndex, PackProgress, RangeFetch } from "./pack";
import { assembleCard, httpRangeFetch, parseIndex } from "./pack";
import type { CatalogGame, CatalogIcon, CatalogSource, GameEntry, GameJob, GamesState, InstalledGame } from "./types";

export const GAMES_FOLDER = "games";
const INSTALLED_NAME = "installed.json";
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
  launcherName: string;
  cardRoot?: string;
  complete: boolean;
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
  /** After a game was installed, updated or removed: the games on this computer. */
  onInstalled?: (games: InstalledGame[]) => void | Promise<void>;
  /** A copy of the game the player added themselves, file for file, that is still on this computer: its files are
   * where the download starts from. */
  ownCopy?: (game: CatalogGame) => Promise<{ launcherPath: string; sdPath: string } | null>;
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
      return typeof v.release === "string" && typeof v.launcherName === "string" ? v : null;
    } catch {
      return null;
    }
  }

  private paths(id: string, launcherName: string): { launcherPath: string; sdPath: string } {
    return {
      launcherPath: path.join(this.folder(id), "launcher", launcherName),
      sdPath: path.join(this.folder(id), "sd.raw"),
    };
  }

  /** The games whose files are whole on this computer (also ones the catalog no longer lists). */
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
          ...this.paths(id, record.launcherName),
          ...(record.cardRoot ? { cardRoot: record.cardRoot } : {}),
        });
      }
    }
    return games;
  }

  async state({ refresh = false }: { refresh?: boolean } = {}): Promise<GamesState> {
    const catalog = await this.readCatalog(refresh);
    const games: GameEntry[] = [];
    for (const game of catalog) {
      const record = await this.record(game.id);
      games.push({
        game,
        status: !record?.complete ? "notInstalled" : record.release === game.release ? "installed" : "update",
        ...(record?.complete ? { installedRelease: record.release } : {}),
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
    if (record?.complete && record.release === game.release) {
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
      const { launcherPath, sdPath } = this.paths(id, game.launcher.name);
      await mkdir(path.dirname(launcherPath), { recursive: true });
      const next: InstalledRecord = {
        id,
        name: game.name,
        release: game.release,
        launcherName: game.launcher.name,
        ...(game.card.root ? { cardRoot: game.card.root } : {}),
        complete: false,
      };
      await writeFile(path.join(folder, INSTALLED_NAME), JSON.stringify(next, null, 2));
      // An older release's launcher file under another name goes.
      if (record && record.launcherName !== game.launcher.name) {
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
      // Its makers' downloads first, our store last. A failure goes on to the next one; only the last one's
      // reaches the player.
      const routes: Route[] = [
        ...(game.sources ?? []).map((source): Route => ({ kind: "source", source })),
        ...(game.launcher.url && game.card.parts.length > 0 ? [{ kind: "store" } as const] : []),
      ];
      // The player's own copy of the game, copied in and checked chunk by chunk: nothing to download.
      const seeded =
        (await this.fromOwnCopy(game, { launcherPath, sdPath })) &&
        (await this.cardMatches(game, index, sdPath, signal));
      if (seeded) {
        this.log(
          `${game.name} ${game.release} is installed from the player's own copy: 0 bytes downloaded, ` +
            `${Math.round((this.now() - started) / 1000)} s`,
        );
      }
      const sameRelease = record?.release === game.release;
      for (let i = 0; i < (seeded ? 0 : routes.length); i++) {
        const route = routes[i];
        try {
          const fetched =
            route.kind === "store"
              ? await this.fromStore(game, index, { launcherPath, sdPath, fetchRange, signal })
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
      for (const leftover of [`${sdPath}.packed`, `${sdPath}.part`, `${launcherPath}.part`]) {
        await rm(leftover, { force: true });
      }
      await writeFile(path.join(folder, INSTALLED_NAME), JSON.stringify({ ...next, complete: true }, null, 2));
    } catch (err) {
      const cancelled = signal.aborted;
      this.error = cancelled ? null : { id, message: err instanceof Error ? err.message : String(err) };
      this.log(`${game.name} ${game.release}: the download ${cancelled ? "was cancelled" : `failed: ${err}`}`);
      this.job = null;
      this.abort = null;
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
   * The player's own copy of the game, when the card is not here yet: its launcher and card copied in. A player who
   * added a catalog game's folder before it was in the catalog has it under the catalog's name, and its download is
   * a copy (Sarah's board, 2026-12-02: "it's the built in rex raturdays ... i'd rather just redownload it"). True when
   * the card was copied (then checked chunk by chunk; a card that is not the index's is fixed by the downloads).
   */
  private async fromOwnCopy(game: CatalogGame, opts: { launcherPath: string; sdPath: string }): Promise<boolean> {
    const { launcherPath, sdPath } = opts;
    const here = await stat(sdPath).then(
      () => true,
      () => false,
    );
    const copy = !here && this.options.ownCopy ? await this.options.ownCopy(game).catch(() => null) : null;
    if (!copy) {
      return false;
    }
    const cardBytes = await stat(copy.sdPath).then(
      (s) => s.size,
      () => -1,
    );
    if (cardBytes !== game.card.bytes || (await sha256File(copy.launcherPath)) !== game.launcher.sha256) {
      return false;
    }
    await this.ensureSpace(path.dirname(sdPath), game.card.bytes, game);
    try {
      await copyFile(copy.launcherPath, launcherPath);
      await copyFile(copy.sdPath, `${sdPath}.part`);
      await rename(`${sdPath}.part`, sdPath);
    } catch (err) {
      this.log(`${game.name}: the player's own copy at ${copy.sdPath} could not be copied (${err}); downloading it`);
      return false;
    }
    this.log(`${game.name} ${game.release}: copied from the player's own copy at ${copy.sdPath}`);
    return true;
  }

  /**
   * The game's files from our store: the launcher file, then the card made from the pack (what the card already
   * holds right is kept). Resolves with the bytes downloaded.
   */
  private async fromStore(
    game: CatalogGame,
    index: PackIndex,
    opts: { launcherPath: string; sdPath: string; fetchRange: RangeFetch; signal: AbortSignal },
  ): Promise<number> {
    const { launcherPath, sdPath, fetchRange, signal } = opts;
    // Room for the card before its first byte: its whole size for a first install, nothing more for an update.
    const have = await stat(sdPath).then(
      (s) => s.size,
      () => 0,
    );
    await this.ensureSpace(path.dirname(sdPath), Math.max(0, game.card.bytes - have), game);
    let fetched = 0;
    if ((await sha256File(launcherPath)) !== game.launcher.sha256) {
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
      parts: game.card.parts,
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
    source: CatalogSource,
    index: PackIndex,
    opts: { launcherPath: string; sdPath: string; sameRelease: boolean; signal: AbortSignal },
  ): Promise<number> {
    const { launcherPath, sdPath, signal } = opts;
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
          launcherEntry.size !== game.launcher.bytes ||
          cardEntry.size !== game.card.bytes ||
          !readableMethod(launcherEntry.method) ||
          !readableMethod(cardEntry.method)
        ) {
          throw new GamesError(`The download at ${where} is not the one the list of games names.`);
        }
        if ((await sha256File(launcherPath)) !== game.launcher.sha256) {
          await extractRemoteEntries(zip, [{ entry: launcherEntry, file: launcherPath }], {
            fetch: this.fetchFn,
            signal,
          });
          fetched += launcherEntry.compressedSize;
          if ((await sha256File(launcherPath)) !== game.launcher.sha256) {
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
    await rm(this.folder(id), { recursive: true, force: true });
    this.log(`${id}: its files were deleted from this computer`);
    await this.options.onInstalled?.(await this.installed());
    await this.emit();
  }
}
