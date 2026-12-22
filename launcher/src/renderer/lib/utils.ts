import { STOCK_CHARACTERS } from "@brawl_assets/catalog";
import { characterStockKeys, gameCharacterStock } from "@common/game_characters";
import type { GameRef } from "@common/game_stages";
import { isPPlus } from "@common/game_stages";
import type { GameCharacterIconEntry } from "@game_assets/types";
import isEqual from "lodash/isEqual";
import { useEffect } from "react";
import { create } from "zustand";

import { assetUrl, useGameAssets } from "@/styles/game_theme";

/** A 1x1 transparent image, for when no stock icon is available (no placeholder art). */
const EMPTY_IMAGE = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

const STOCK_NAME_BY_KEY = new Map(STOCK_CHARACTERS.map((c) => [c.key, c.name]));

export { characterStockKeys };

type GameCharacterIcons = Record<string, GameCharacterIconEntry>;

/** A game's portraits as last read (null: none, no card of it), when they were asked for, and the asking going on. */
type AskedGame = { icons: GameCharacterIcons | null; askedAt: number; asking: Promise<void> | null };

/**
 * An icon first shown this long after its game was last asked for asks again: a mod installed or updated while the
 * launcher is open has its portraits without a restart. The launcher answers from its cache while the card is the same.
 */
const ASK_AGAIN_MS = 15_000;

/**
 * The mods' character portraits and names (Cobalt, REX, R+, Combo Mode), read from the player's own card of each when
 * first shown (ppo-game-assets' game_character_icons). Cleared when a new theme extraction empties the asset cache.
 */
const useGameCharacterIconStore = create<{ extractedAt: string | null; byGame: Record<string, AskedGame> }>(() => ({
  extractedAt: null,
  byGame: {},
}));

const themeExtractedAt = () => useGameAssets.getState().state?.manifest?.extractedAt ?? null;

/**
 * Asks for a mod's portraits and names, unless they were asked for just now; resolves once they are in (at once for
 * Project+, and before the theme is extracted). For names wanted where no icon of the game may have been shown.
 */
export function loadGameCharacterIcons(game: GameRef): Promise<void> {
  const extractedAt = themeExtractedAt();
  const api = window.launcher?.gameAssets;
  if (!game || isPPlus(game) || !extractedAt || !api?.gameCharacterIcons) {
    return Promise.resolve();
  }
  const store = useGameCharacterIconStore;
  if (store.getState().extractedAt !== extractedAt) {
    store.setState({ extractedAt, byGame: {} });
  }
  const last = store.getState().byGame[game];
  if (last && (last.asking || Date.now() - last.askedAt < ASK_AGAIN_MS)) {
    return last.asking ?? Promise.resolve();
  }
  const set = (asked: AskedGame) => store.setState((s) => ({ byGame: { ...s.byGame, [game]: asked } }));
  const askedAt = Date.now();
  const before = last?.icons ?? null;
  const asking = api
    .gameCharacterIcons(game)
    .catch(() => null)
    .then((icons) => {
      if (store.getState().extractedAt === extractedAt) {
        // (The same again: the same object, so nothing is drawn again.)
        set({ icons: isEqual(icons, before) ? before : icons, askedAt, asking: null });
      }
    });
  set({ icons: before, askedAt, asking });
  return asking;
}

/** Resets the in-memory mod character icon cache (for tests). */
export function resetGameCharacterIcons() {
  useGameCharacterIconStore.setState({ extractedAt: null, byGame: {} });
}

/**
 * Has a mod's portraits read from the player's own card when first shown, and draws the component again when they
 * arrive or change. The portraits, for a callback's dependencies; getGameCharacterIcon and getGameCharacterName give
 * a character's. Nothing for Project+.
 */
export function useEnsureGameCharacterIcons(game?: GameRef): GameCharacterIcons | null {
  const extractedAt = useGameAssets((s) => s.state?.manifest?.extractedAt ?? null);
  const icons = useGameCharacterIconStore((s) =>
    game && s.extractedAt === extractedAt ? s.byGame[game]?.icons ?? null : null,
  );
  useEffect(() => {
    void loadGameCharacterIcons(game);
  }, [game, extractedAt]);
  return icons;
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
  const { extractedAt, byGame } = useGameCharacterIconStore.getState();
  return game && extractedAt && extractedAt === themeExtractedAt()
    ? byGame[game]?.icons?.[String(characterId)]
    : undefined;
}

/**
 * A character's icon in a game (mm's id; "" or undefined for Project+):
 *  - For Project+: P+'s stock icon (or EMPTY_IMAGE).
 *  - For a BrawlEx mod (Cobalt, REX, R+, Combo Mode): the portrait extracted from the player's own card of that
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
