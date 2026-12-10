import { extractModCharacterIcons } from "@brawl_assets/mod_characters";
import { SdSource } from "@brawl_assets/sources";
import { hasModCharacters } from "@common/game_characters";
import electronLog from "electron-log";
import { mkdir, readFile, rm, stat, writeFile } from "node:fs/promises";
import path from "path";

import type { GameCard } from "./game_stage_icons";
import type { GameCharacterIconEntry } from "./types";

const log = electronLog.scope("game_assets");

/** Bump when the BrawlEx character extractor changes in a way that needs re-extraction. */
const EXTRACTION_VERSION = 2;

type Saved = {
  version: number;
  path: string;
  size: number;
  mtimeMs: number;
  characters: Record<string, GameCharacterIconEntry>;
};

/**
 * Character portraits of BrawlEx / P+Ex plugin games (Cobalt, REX, REX Raturdays TE, P+Ex), read from the player's
 * own card of each when first shown: `<cache>/games/<game>/characters/<kind>.png`, with
 * `games/<game>/characters.json` recording which card they came from (read again when it changes). In the theme's
 * folder, which a new theme extraction empties: the renderer asks again after one.
 */
export class GameCharacterIcons {
  private readonly inFlight = new Map<string, Promise<Record<string, GameCharacterIconEntry> | null>>();

  constructor(
    private readonly cacheDir: string,
    private readonly findCard: (game: string) => Promise<GameCard | null>,
    /** Resolves when the theme is not being extracted (an extraction empties the folder first). */
    private readonly idle: () => Promise<void> = async () => undefined,
  ) {}

  /** The game's character icons and names by gmCharacterKind, or null without a card or icons. */
  async get(game: string): Promise<Record<string, GameCharacterIconEntry> | null> {
    let p = this.inFlight.get(game);
    if (!p) {
      p = this.load(game).finally(() => this.inFlight.delete(game));
      this.inFlight.set(game, p);
    }
    return p;
  }

  private async load(game: string): Promise<Record<string, GameCharacterIconEntry> | null> {
    // Only known mod ids: the id names a folder under `<cacheDir>/games/`.
    if (!hasModCharacters(game)) {
      return null;
    }
    const card = await this.findCard(game);
    const st = card ? await stat(card.sdPath).catch(() => null) : null;
    if (!card || !st) {
      return null;
    }
    await this.idle();
    const dir = `games/${game}`;
    const savedFile = path.join(this.cacheDir, "games", game, "characters.json");
    const saved = await readFile(savedFile, "utf8")
      .then((t) => JSON.parse(t) as Saved)
      .catch(() => null);
    if (
      saved &&
      saved.version === EXTRACTION_VERSION &&
      saved.path === card.sdPath &&
      saved.size === st.size &&
      saved.mtimeMs === st.mtimeMs
    ) {
      return Object.keys(saved.characters).length > 0 ? saved.characters : null;
    }
    const started = Date.now();
    await rm(path.join(this.cacheDir, "games", game, "characters"), { recursive: true, force: true });
    const sd = await SdSource.open(card.sdPath, `/${card.folder}/pf/`);
    let characters: Record<string, GameCharacterIconEntry> = {};
    try {
      const r = await extractModCharacterIcons(
        sd,
        async (rel, data) => {
          const full = path.join(this.cacheDir, ...rel.split("/"));
          await mkdir(path.dirname(full), { recursive: true });
          await writeFile(full, data);
        },
        `${dir}/characters`,
      );
      characters = r.characters;
    } finally {
      await sd.close();
    }
    const next: Saved = {
      version: EXTRACTION_VERSION,
      path: card.sdPath,
      size: st.size,
      mtimeMs: st.mtimeMs,
      characters,
    };
    await mkdir(path.dirname(savedFile), { recursive: true });
    await writeFile(savedFile, JSON.stringify(next, null, 2));
    log.info(`Read ${Object.keys(characters).length} character icons of ${game} in ${Date.now() - started} ms`);
    return Object.keys(characters).length > 0 ? characters : null;
  }
}
