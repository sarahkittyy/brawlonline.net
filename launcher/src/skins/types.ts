// The Skins tab (docs/design/skins.md): a fighter's costumes shown live by the game, and the
// Project+ HD texture pack.
export type HdTexturesState = {
  installed: boolean;
  /** Dolphin's custom textures are on (they show in game). */
  enabled: boolean;
};

export type SkinPreviewRequest = {
  /** gmCharacterKind. */
  kind: number;
  /** The CSS costume (Masquerade's slot). */
  slot: number;
  /** A costume file (.pac) to show in that slot instead of the card's (a skin being tried). */
  file?: string;
};

/** The preview's picture (motion JPEG on 127.0.0.1, the fighter in it now the request's), or why there is none. */
export type SkinPreviewResult = { ok: true; url: string } | { ok: false; error: string };

export type HdTexturesProgress = {
  state: "idle" | "installing" | "error";
  current: number;
  total: number;
  error?: string;
};

// The player's own skins (docs/design/skins-library.md; ppo-skins library.rs).

export type BoneCheck = "same" | "different" | "unknown";

export type SkinSource =
  | { kind: "file" }
  | { kind: "gamebanana"; modId: number; fileId: number; page: string }
  | { kind: "brawlMart"; id: string; share: string; page: string }
  | { kind: "url"; url: string };

/** The checks' verdict (ppo-mod-pack verify.rs). */
export type Verdict = "safe" | "offlineOnly" | "refused";

export type LibrarySkin = {
  sha256: string;
  size: number;
  /** The game build, "pplus". */
  build: string;
  /** Masquerade's cosmetic id. */
  fighter: number;
  /** gmCharacterKind. */
  kind: number;
  /** The build's own CSS slot it stands for (its team colour). */
  baseSlot: number;
  /** Its CSS slot on this machine as of the last game start, while enabled. */
  slot?: number;
  fileNo?: number;
  enabled: boolean;
  name: string;
  source: SkinSource;
  /** Milliseconds since 1970. */
  addedAt: number;
  checks: {
    bones: BoneCheck;
    unpacked: number;
    fits: boolean;
    verdict?: Verdict;
    /** Finding codes: tooLarge, skeleton, noCard, structure, aligned. */
    findings?: string[];
  };
  author?: string;
  /** The costume's path in what it came in. */
  origin?: string;
  hasCsp: boolean;
  hasStc: boolean;
  hasBp: boolean;
  /** The other builds it is on in (`BrawlBuild.id`), and the costume file's number it replaces there. */
  replaces?: Record<string, number>;
};

/** Another Brawl build installed (its id in the games catalog). */
export type BrawlBuild = { id: string; name: string };

/** One of a build's costumes a skin may replace: its file's number, and whether the skin may show there online. */
export type ReplaceSlot = { no: number; online: boolean };

/** The skins, and the folder of their files (`<sha256>.pac`). */
export type Library = { skins: LibrarySkin[]; folder: string };

export type ImportRefusal = { reason: "noCostume" } | { reason: "notACostume"; path: string; detail: string };

export type ImportResult = { added: LibrarySkin[]; refused: ImportRefusal[] };

/** Where the Install list comes from. */
export type ListingSource = "gamebanana" | "brawlMart";

/** An entry of the Install list. */
export type ListingItem = {
  source: ListingSource;
  /** The source's id (GameBanana's mod id, Brawl Mart's "id/share"). */
  id: string;
  name: string;
  author: string;
  thumb: string | null;
  page: string;
  downloads: number;
  likes: number;
  /** Seconds since 1970. */
  updated: number;
};

export type ListingPage = { items: ListingItem[]; more: boolean };

export type ListingSort = "popular" | "new";

/** It may be enabled (library.rs SkinChecks::usable): not refused and it fits (before the packaging tool: the
 * fighter's own skeleton, and it fits). */
export const skinUsable = (skin: LibrarySkin) =>
  skin.checks.verdict
    ? skin.checks.verdict !== "refused" && skin.checks.fits
    : skin.checks.bones === "same" && skin.checks.fits;

/** It plays online (library.rs SkinChecks::online): exactly the stock skeleton, sizes within online play's. */
export const skinOnline = (skin: LibrarySkin) => skin.checks.verdict === "safe";

export type SkinsApi = {
  /** How many costumes `kind` has on the character select screen (0: none, or no card). */
  slotCount(kind: number): Promise<number>;
  preview(req: SkinPreviewRequest): Promise<SkinPreviewResult>;
  /** The tab closed: the preview's Dolphin goes. */
  stopPreview(): Promise<void>;
  hdTexturesState(): Promise<HdTexturesState & { progress: HdTexturesProgress }>;
  installHdTextures(): Promise<void>;
  cancelHdTextures(): Promise<void>;
  removeHdTextures(): Promise<void>;
  setCustomTextures(on: boolean): Promise<void>;
  onHdTexturesProgress(handle: (progress: HdTexturesProgress) => void): () => void;
  /** The library, in the order added. */
  library(): Promise<Library>;
  /** Adds the skins in these files (.zip, or costume files). */
  importSkins(paths: string[]): Promise<ImportResult>;
  enableSkin(sha256: string, on: boolean): Promise<Library>;
  removeSkin(sha256: string): Promise<Library>;
  /** The other Brawl builds installed. */
  builds(): Promise<BrawlBuild[]>;
  /** The costumes of `build` a skin may replace. */
  replaceSlots(sha256: string, build: string): Promise<ReplaceSlot[]>;
  /** Puts a skin in the place of a costume of `build` (`no` absent: the best one), or takes it off that build. */
  replaceCostume(sha256: string, build: string, on: boolean, no?: number): Promise<Library>;
  /** A picture that came with a skin (a data: URL), or null. */
  skinPicture(sha256: string, kind: "csp" | "stc" | "bp"): Promise<string | null>;
  /** The Install list of a fighter (gmCharacterKind), page from 1. */
  listing(kind: number, page: number, sort: ListingSort, source: ListingSource): Promise<ListingPage>;
  installListing(item: ListingItem): Promise<ImportResult>;
  /** Installs a link (GameBanana, Brawl Mart, MediaFire, Dropbox, Drive, a file's) . */
  importLink(url: string): Promise<ImportResult>;
  /** The thumbnails made of these skins (data: URLs); the others are made, these first, each coming to `onThumbnail`. */
  thumbnails(shas: string[]): Promise<Record<string, string>>;
  onThumbnail(handle: (sha256: string, url: string | null) => void): () => void;
};
