import { SdSource } from "@brawl_assets/sources";
import { extractStageIcons } from "@brawl_assets/stages";
import { gameKnownStages, knowsGameStages } from "@common/game_stages";
import { PPLUS_ONLINE_GAME } from "@common/online_games";
import electronLog from "electron-log";
import { mkdir, readFile, stat, writeFile } from "node:fs/promises";
import path from "path";

const log = electronLog.scope("game_assets");

/** A plugin game's card on this PC: the image and the build's folder on it. */
export type GameCard = { sdPath: string; folder: string };

type Saved = { path: string; size: number; mtimeMs: number; stages: Record<string, string> };

/**
 * The stage select icons of the plugin games other than Project+ (common/game_stages.ts), from the player's own card
 * of each: `<cache>/games/<game>/stages/<id>.png`, with `games/<game>/card.json` saying which card they came from
 * (read again when it changes). Project+'s are the theme's (extract.ts). In the theme's folder, which a new
 * extraction empties: the renderer asks again after one.
 */
export class GameStageIcons {
  private readonly inFlight = new Map<string, Promise<Record<string, string> | null>>();

  constructor(
    private readonly cacheDir: string,
    private readonly findCard: (game: string) => Promise<GameCard | null>,
    /** Resolves when the theme is not being extracted (an extraction empties the folder first). */
    private readonly idle: () => Promise<void> = async () => undefined,
  ) {}

  /** The game's icons by stage id (files in the cache), or null: Project+, a game without a table or a card. */
  async get(game: string): Promise<Record<string, string> | null> {
    let p = this.inFlight.get(game);
    if (!p) {
      p = this.load(game).finally(() => this.inFlight.delete(game));
      this.inFlight.set(game, p);
    }
    return p;
  }

  private async load(game: string): Promise<Record<string, string> | null> {
    // (Only the games of the table: the id names a folder.)
    if (game === PPLUS_ONLINE_GAME || !knowsGameStages(game)) {
      return null;
    }
    const card = await this.findCard(game);
    const st = card ? await stat(card.sdPath).catch(() => null) : null;
    if (!card || !st) {
      return null;
    }
    await this.idle();
    const dir = `games/${game}`;
    const savedFile = path.join(this.cacheDir, "games", game, "card.json");
    const saved = await readFile(savedFile, "utf8")
      .then((t) => JSON.parse(t) as Saved)
      .catch(() => null);
    if (saved && saved.path === card.sdPath && saved.size === st.size && saved.mtimeMs === st.mtimeMs) {
      return Object.keys(saved.stages).length > 0 ? saved.stages : null;
    }
    const started = Date.now();
    const sd = await SdSource.open(card.sdPath, `/${card.folder}/pf/`);
    let stages: Record<string, string> = {};
    try {
      const r = await extractStageIcons(
        sd,
        async (rel, data) => {
          const full = path.join(this.cacheDir, ...rel.split("/"));
          await mkdir(path.dirname(full), { recursive: true });
          await writeFile(full, data);
        },
        gameKnownStages(game),
        `${dir}/stages`,
      );
      stages = Object.fromEntries(Object.entries(r.stages).map(([id, e]) => [id, e.file]));
      if (r.missing.length > 0) {
        log.warn(`${game}'s stage icons not found: ${r.missing.join(", ")}`);
      }
    } finally {
      await sd.close();
    }
    const next: Saved = { path: card.sdPath, size: st.size, mtimeMs: st.mtimeMs, stages };
    await mkdir(path.dirname(savedFile), { recursive: true });
    await writeFile(savedFile, JSON.stringify(next, null, 2));
    log.info(`Read ${Object.keys(stages).length} stage icons of ${game} in ${Date.now() - started} ms`);
    return Object.keys(stages).length > 0 ? stages : null;
  }
}
