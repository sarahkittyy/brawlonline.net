import type { ListingItem, ListingPage, ListingQuery, SkinPreviewResult, SkinSource } from "@skins/types";

// The Stages tab (docs/design/stages.md; ppo-stages).

/** One layout of a stage: what one combination of buttons picks on the stage select. */
export type StageLayout = {
  id: string;
  /** The stage's number, as `gameStages` has it. */
  stage: number;
  /** The buttons held for it ("" for none); not one for a secret layout. */
  keys: string[];
  /** Its own name; the stage's own layout has none. */
  name: string;
};

/** Why a stage can't be used, or not online (ppo-stages fit.rs `Finding`). */
export type StageFinding = "otherLayout" | "otherMoves" | "hiddenModels" | "tooLarge" | "broken";

/** A stage skin of the player's (ppo-stages library.rs). */
export type StageSkin = {
  sha256: string;
  name: string;
  /** Its file's path in what it came in. */
  file: string;
  author?: string;
  source: SkinSource;
  size: number;
  checks: {
    /** The layouts it can take the looks of, the one it was made for first: online too. */
    fits: string[];
    /** The layout its file stands in for offline, when it plays another way than every one of the game's. */
    offline?: string;
    findings?: StageFinding[];
  };
  /** Milliseconds since 1970. */
  addedAt: number;
  /** Its mod's first screenshot. */
  picture?: string;
};

/**
 * The stages of the game `build`: its layouts, the player's stages as they were checked for it, and which layout shows
 * which (by sha256).
 */
export type StageLibrary = {
  build: string;
  layouts: StageLayout[];
  skins: StageSkin[];
  on: Record<string, string>;
};

/** A mod looked at before it is installed: its stages, and those that can't be used. */
export type LookedStages = { key: string; added: StageSkin[]; refused: StageSkin[]; layouts: StageLayout[] };

/** What an install added, and the library after it. */
export type InstalledStages = { added: StageSkin[]; refused: StageSkin[]; library: StageLibrary };

/** The layouts it may be on. */
export const layoutsFor = (skin: StageSkin): string[] =>
  skin.checks.offline ? [...skin.checks.fits, skin.checks.offline] : skin.checks.fits;

export const stageOnline = (skin: StageSkin) => skin.checks.fits.length > 0;
export const stageUsable = (skin: StageSkin) => layoutsFor(skin).length > 0;

/** (`build`: the game it is for, `BrawlBuild.id`.) */
export type StagesApi = {
  library(build: string): Promise<StageLibrary>;
  /** Puts a stage on a layout, or takes it off; no layout: the one it was made for, or all it is on. */
  turn(build: string, sha256: string, on: boolean, layout?: string): Promise<StageLibrary>;
  remove(build: string, sha256: string): Promise<StageLibrary>;
  /** GameBanana's stages, page from 1. (Only Project+'s have marks: the checked list is of its stages.) */
  listing(build: string, query: Omit<ListingQuery, "kind">, page: number): Promise<ListingPage>;
  /** The mod with this id, as the list has it. */
  listingItem(build: string, id: string): Promise<ListingItem>;
  /** Downloads and checks an entry without installing it. (Its progress is told by the skins' `onListingProgress`.) */
  look(build: string, item: ListingItem): Promise<LookedStages>;
  /** Installs an entry; `shas`: only these of its stages. Null: it was cancelled. */
  install(build: string, item: ListingItem, shas?: string[]): Promise<InstalledStages | null>;
  cancel(item: ListingItem): Promise<void>;
  /** Shows a stage in the skins' live preview, on `layout`; `looked`: of a mod looked at (its `key`). */
  preview(build: string, sha256: string, layout: string, looked?: string): Promise<SkinPreviewResult>;
};
