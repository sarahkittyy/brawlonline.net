import type { EmptyPayload } from "utils/ipc";
import { _, makeEndpoint } from "utils/ipc";

import type { GameAssetsState, GameCharacterIconEntry } from "./types";

export const ipc_getGameAssetsState = makeEndpoint.main(
  "gameAssets_getState",
  <EmptyPayload>_,
  <{ state: GameAssetsState }>_,
);

export const ipc_extractGameAssets = makeEndpoint.main(
  "gameAssets_extract",
  <EmptyPayload>_,
  <{ state: GameAssetsState }>_,
);

export const ipc_gameAssetsStateChangedEvent = makeEndpoint.renderer(
  "gameAssets_stateChanged",
  <{ state: GameAssetsState }>_,
);

/**
 * A plugin game's stage select icons (common/game_stages.ts), from the player's card of it: files in the asset
 * cache by stage id; null without a card of that game or a table of its stages. Project+'s are the manifest's.
 */
export const ipc_getGameStageIcons = makeEndpoint.main(
  "gameAssets_getGameStageIcons",
  <{ game: string }>_,
  <{ stages: Record<string, string> | null }>_,
);

/**
 * A BrawlEx mod's character portraits and names (Cobalt, REX, Raturdays, P+Ex), from the player's card of it:
 * entries by `gmCharacterKind`; null without a card of that game. Project+'s are the manifest's stock icons.
 */
export const ipc_getGameCharacterIcons = makeEndpoint.main(
  "gameAssets_getGameCharacterIcons",
  <{ game: string }>_,
  <{ characters: Record<string, GameCharacterIconEntry> | null }>_,
);
