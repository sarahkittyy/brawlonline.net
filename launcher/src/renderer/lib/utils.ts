import { STOCK_CHARACTERS } from "@brawl_assets/catalog";
import { characterStockKeys, gameCharacterStock, hasModCharacters } from "@common/game_characters";
import type { GameRef } from "@common/game_stages";
import { isPPlus } from "@common/game_stages";
import type { GameCharacterIconEntry } from "@game_assets/types";
import { useEffect } from "react";
import { create } from "zustand";

import { assetUrl, useGameAssets } from "@/styles/game_theme";

/** A 1x1 transparent image, for when no stock icon is available (no placeholder art). */
export const EMPTY_IMAGE = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

const STOCK_NAME_BY_KEY = new Map(STOCK_CHARACTERS.map((c) => [c.key, c.name]));

export { characterStockKeys };

type GameCharCacheEntry =
  | { kind: "loading" }
  | { kind: "ready"; characters: Record<string, GameCharacterIconEntry> }
  | { kind: "none"; at: number };

/** Retry a missing-card lookup after this long so installing a mod populates icons without restarting. */
const RETRY_MISSING_MS = 15_000;

/**
 * Other BrawlEx/P+Ex games' character portraits (Cobalt, REX, Raturdays, P+Ex), extracted on demand from the
 * player's own card of each when first shown. Cleared when a new theme extraction empties the asset cache.
 */
const useGameCharacterIconStore = create<{
  extractedAt: string | null;
  byGame: Record<string, GameCharCacheEntry>;
}>(() => ({ extractedAt: null, byGame: {} }));

function askGameCharacterIcons(game: string, extractedAt: string) {
  const store = useGameCharacterIconStore;
  if (store.getState().extractedAt !== extractedAt) {
    store.setState({ extractedAt, byGame: {} });
  }
  const cur = store.getState().byGame[game];
  if (cur?.kind === "loading" || cur?.kind === "ready") {
    return;
  }
  if (cur?.kind === "none" && Date.now() - cur.at < RETRY_MISSING_MS) {
    return;
  }
  const api = window.electron?.gameAssets;
  if (!api?.gameCharacterIcons) {
    return;
  }
  store.setState((s) => ({ byGame: { ...s.byGame, [game]: { kind: "loading" } } }));
  void api
    .gameCharacterIcons(game)
    .catch(() => null)
    .then((characters) => {
      if (store.getState().extractedAt !== extractedAt) {
        return;
      }
      const next: GameCharCacheEntry =
        characters && Object.keys(characters).length > 0
          ? { kind: "ready", characters }
          : { kind: "none", at: Date.now() };
      store.setState((s) => ({ byGame: { ...s.byGame, [game]: next } }));
    });
}

/** Resets the in-memory mod character icon cache (for tests). */
export function resetGameCharacterIcons() {
  useGameCharacterIconStore.setState({ extractedAt: null, byGame: {} });
}

/**
 * Triggers extraction of a mod's character portraits from the player's own SD card when first shown and subscribes
 * the component so it re-renders once they arrive. No-op for Project+ and unknown/non-BrawlEx games.
 */
export function useEnsureGameCharacterIcons(game?: GameRef) {
  const mod = hasModCharacters(game);
  const extractedAt = useGameAssets((s) => s.state?.manifest?.extractedAt ?? null);
  useGameCharacterIconStore((s) => (mod && s.extractedAt === extractedAt ? s.byGame[game] : undefined));
  useEffect(() => {
    if (mod && extractedAt) {
      askGameCharacterIcons(game, extractedAt);
    }
  }, [mod, game, extractedAt]);
}

/**
 * Stock icon for a character, from the stock icons extracted from the user's own
 * Brawl disc / P+ SD card. Slippi bundles Melee stock icons; we cannot bundle game art.
 */
export const getCharacterIcon = (characterId: number | undefined, _characterColor: number | undefined = 0): string => {
  const manifest = useGameAssets.getState().state?.manifest;
  const key = characterId != null ? characterStockKeys[characterId] : undefined;
  const stock = key && manifest ? manifest.stocks[key] : undefined;
  return stock ? assetUrl(stock.file) : EMPTY_IMAGE;
};

function getModCharacterEntry(game: GameRef, characterId: number): GameCharacterIconEntry | undefined {
  if (!hasModCharacters(game)) {
    return undefined;
  }
  const manifest = useGameAssets.getState().state?.manifest;
  if (!manifest?.extractedAt) {
    return undefined;
  }
  const store = useGameCharacterIconStore.getState();
  const entry = store.extractedAt === manifest.extractedAt ? store.byGame[game] : undefined;
  return entry?.kind === "ready" ? entry.characters[String(characterId)] : undefined;
}

/**
 * A character's icon in a game (mm's id; "" or undefined for Project+):
 *  - For Project+: P+'s stock icon (or EMPTY_IMAGE).
 *  - For a BrawlEx mod (Cobalt, REX, Raturdays, P+Ex): the portrait extracted from the player's own card of that
 *    mod when installed, else P+'s stock icon when P+ has that character, else null (for the caller's placeholder).
 */
export const getGameCharacterIcon = (game: GameRef, characterId: number, costume = 0): string | null => {
  if (isPPlus(game)) {
    return getCharacterIcon(characterId, costume);
  }
  const modFile = getModCharacterEntry(game, characterId)?.file;
  if (modFile) {
    return assetUrl(modFile);
  }
  const manifest = useGameAssets.getState().state?.manifest;
  const key = gameCharacterStock(game, characterId);
  const stock = key && manifest ? manifest.stocks[key] : undefined;
  return stock ? assetUrl(stock.file) : null;
};

/**
 * A character's display name in a game (mm's id; "" or undefined for Project+):
 *  - For a BrawlEx mod with the player's card installed: the fighter's name from `CosmeticXX.dat` when present
 *    (e.g. "PAC-MAN", "Cloud", "Excitebike", "Mage Ganondorf").
 *  - Otherwise: the vanilla / P+ roster name when that character maps to a known P+ stock key, else undefined.
 */
export const getGameCharacterName = (game: GameRef, characterId: number): string | undefined => {
  const modName = getModCharacterEntry(game, characterId)?.name;
  if (modName) {
    return modName;
  }
  const key = gameCharacterStock(game, characterId);
  return key ? STOCK_NAME_BY_KEY.get(key) : undefined;
};

/** Stage images: none yet (Slippi bundles Melee stage art; ours would also have to come from the disc). */
export const getStageImage = (_stageId: number): string => {
  return "";
};

export const toOrdinal = (i: number): string => {
  const j = i % 10,
    k = i % 100;
  if (j === 1 && k !== 11) {
    return i + "st";
  }
  if (j === 2 && k !== 12) {
    return i + "nd";
  }
  if (j === 3 && k !== 13) {
    return i + "rd";
  }
  return i + "th";
};

// Converts number of bytes into a human readable format.
// Based on code available from:
// https://coderrocketfuel.com/article/get-the-total-size-of-all-files-in-a-directory-using-node-js
export const humanReadableBytes = (bytes: number): string => {
  const sizes = ["bytes", "KB", "MB", "GB", "TB"];
  if (bytes > 0) {
    const i = Math.floor(Math.log(bytes) / Math.log(1024));
    return `${(bytes / Math.pow(1024, i)).toFixed(1)} ${sizes[i]}`;
  }

  return `0 ${sizes[0]}`;
};
