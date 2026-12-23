/**
 * The launcher's look comes from the user's own copy of Brawl and the P+ SD
 * card: menu frames, panels, fonts and stock icons are extracted at first run
 * into a local cache (never shipped, never committed). See src/brawl_assets for
 * the decoders and the asset catalog, and PPLUS_PORTING.md for the rationale.
 */

/** URL scheme the app serves the asset cache on. */
export const GAME_ASSET_SCHEME = "game-asset";
export const GAME_ASSET_BASE_URL = `${GAME_ASSET_SCHEME}://cache/`;

export type NineSlice = { top: number; right: number; bottom: number; left: number };

/** Mirrors `AssetManifest` from src/brawl_assets (kept structural so the renderer needs no Node code). */
export type GameAssetManifest = {
  schemaVersion: number;
  extractedAt: string;
  sources: { disc: string; sd?: string };
  textures: Record<
    string,
    {
      file: string;
      width: number;
      height: number;
      origin: string;
      archive: string;
      entry: string;
      texture?: string;
      format?: string;
      /** Greyscale mask that Brawl tints at runtime (the theme tints it too). */
      greyscale?: boolean;
      slice?: NineSlice;
    }
  >;
  fonts: Record<string, { file: string; family: string; sheets: string[]; metrics: string; origin: string }>;
  stocks: Record<string, { file: string; origin: string }>;
  /**
   * Sound effects as 16-bit PCM WAVs, by role: "chat-message" (Fox's shine as P+ plays it), "invite" (star KO
   * twinkle), "match-found" (the Challenger Approaching siren), "room-joined" (the Wi-Fi connected jingle). Play `${GAME_ASSET_BASE_URL}${sounds[role].file}`, e.g. game-asset://cache/sounds/chat-message.wav.
   * Absent in caches extracted before sounds existed until the manager fills them in.
   */
  sounds?: Record<string, { file: string; origin: string; durationMs: number; sound?: string }>;
  /**
   * P+'s ITEM SWITCH icons by bit ("0".."52", src/common/items.ts): items/<bit>.png. Absent in caches extracted
   * before them until the manager fills them in; empty without a P+ SD card.
   */
  items?: Record<string, { file: string; name: string }>;
  /**
   * P+'s stage select icons by P+ stage id (src/common/stages.ts): stages/<id>.png, 128x112. Absent in caches
   * extracted before them until the manager fills them in; empty without a P+ SD card.
   */
  stages?: Record<string, { file: string; name: string }>;
  missing: string[];
  warnings?: string[];
};

export const enum GameAssetsStatus {
  /** No disc chosen yet, or nothing extracted: the plain fallback look. */
  NONE = "NONE",
  EXTRACTING = "EXTRACTING",
  READY = "READY",
  ERROR = "ERROR",
}

export type GameAssetsState = {
  status: GameAssetsStatus;
  manifest: GameAssetManifest | null;
  progress?: { done: number; total: number; label: string };
  error?: string;
};

/** One extracted character from a BrawlEx mod card: its cached portrait path and display name (from CosmeticXX.dat). */
export type GameCharacterIconEntry = { file: string; name?: string };

export interface GameAssetsApi {
  getState(): Promise<GameAssetsState>;
  /** Re-extract from the current disc and SD card. */
  extract(): Promise<GameAssetsState>;
  onStateChange(handle: (state: GameAssetsState) => void): () => void;
  /** A plugin game's stage select icons from the player's card of it (ipc.ts ipc_getGameStageIcons). */
  gameStageIcons(game: string): Promise<Record<string, string> | null>;
  /** A BrawlEx mod's character portraits and names from the player's card of it (ipc.ts ipc_getGameCharacterIcons). */
  gameCharacterIcons(game: string): Promise<Record<string, GameCharacterIconEntry> | null>;
}
