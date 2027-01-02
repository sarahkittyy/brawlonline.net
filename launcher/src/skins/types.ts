import type { MusicSong } from "@music/types";
import type { StageSkin } from "@stages/types";

// The Skins tab (docs/design/skins.md): a fighter's costumes shown live by the game, and the games' HD textures.
export type HdTexturesState = {
  /** The game they are for (`BrawlBuild.id`), and its name. */
  build: string;
  game: string;
  installed: boolean;
  /** The pack is on, and Dolphin's custom textures are (it shows in game). */
  enabled: boolean;
  /** The bytes it takes, or will once installed. */
  size: number;
  progress: HdTexturesProgress;
};

/** A pack of custom textures of the player's own (ppo-skins texture_packs.rs). */
export type TexturePack = {
  /** Its folder in Dolphin's `Load/Textures`. */
  folder: string;
  /** The game it shows in (`BrawlBuild.id`); empty: every Brawl build. */
  build: string;
  name: string;
  size: number;
  files: number;
  enabled: boolean;
  /** The launcher made it, and may delete it. */
  own: boolean;
  /** Where it is now. */
  path: string;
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
  /**
   * The CSS slot of the Project+ costume the player wants the others to see it as. Absent: the default, `baseSlot`'s, or
   * the costume it has the place of.
   */
  fallback?: number;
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
  /**
   * The other builds it is on in (`BrawlBuild.id`), and the costume file's number it replaces there; "pplus" while it
   * takes a costume's place in Project+ instead of being an extra one.
   */
  replaces?: Record<string, number>;
  /** How many more skins like it Project+ has room for as extra costumes (unknown without the card). */
  room?: number;
};

/**
 * Another Brawl build installed (its id in the games catalog). `without`: Project+'s fighters it has not as fighters of
 * their own (gmCharacterKind; ppo-skins fighters.rs).
 */
export type BrawlBuild = { id: string; name: string; without?: number[] };

/** One of a build's costumes a skin may replace: its file's number, and whether the skin may show there online. */
export type ReplaceSlot = {
  no: number;
  online: boolean;
  /** The costumes on the character select screen that load the file (from 0), and their portraits (data: URLs). */
  css?: number[];
  portraits?: string[];
  /** Project+'s: the other players may see the skin as this costume. */
  others?: boolean;
};

/** The most skins on in one game (ppo-skins library.rs). */
export const MAX_SKINS_ON = 64;

/** The skins, and the folder of their files (`<sha256>.pac`). */
export type Library = { skins: LibrarySkin[]; folder: string };

export type ImportRefusal = { reason: "noCostume" } | { reason: "notACostume"; path: string; detail: string };

/**
 * A skin's picture (a data: URL). `own`: the skin's; else Project+'s of the costume it stands for. `custom`: the
 * player put it there, uploaded or made of the skin; `before` is what a reset brings back.
 */
export type SkinPicture = { url: string; own: boolean; custom?: boolean; before?: SkinPicture | null };

/** Its portrait on the character select screen, stock icon and battle portrait. */
export type PictureKind = "csp" | "stc" | "bp";
export type SkinPictures = Record<PictureKind, SkinPicture | null>;

/** A mod looked at before it is installed (ppo-skins looked.rs): its skins as an install would have them. */
export type LookedMod = { key: string; folder: string; result: ImportResult };

/** Bytes on disk: the library, and what is made again when needed (thumbnails, mods looked at). */
export type SkinsDisk = { skins: number; cache: number };

export type ImportResult = { added: LibrarySkin[]; refused: ImportRefusal[] };

/** What was brought in: skins, how many texture packs, stages, and songs (and why others were not taken). */
export type Imported = ImportResult & {
  packs: number;
  songs: MusicSong[];
  refusedSongs: string[];
  stages: StageSkin[];
};

/** The part of the page something is brought in from: what has more in it is brought in for that. */
export type ImportFrom = "skins" | "stages" | "music";

/** Where an entry of the Install list is from: GameBanana, our own server (ppo-skins own_mods.rs) or SSBM Nucleus (nucleus.rs). */
export type ListingSource = "gamebanana" | "brawlonline" | "nucleus";

/** A screenshot: a small one for a strip of them, and the whole picture. */
export type ListingShot = { small: string; full: string };

/** An entry of the Install list. */
export type ListingItem = {
  source: ListingSource;
  /** The source's id (GameBanana's mod id; `bo<number>`: our own server's; `nu<number>`: SSBM Nucleus's). */
  id: string;
  name: string;
  author: string;
  /** The fighter it is for (gmCharacterKind), when the source says. */
  kind: number | null;
  thumb: string | null;
  /** Its screenshots, the first one first. */
  shots: ListingShot[];
  page: string;
  /** 0 when the list doesn't say (`listingDownloads`). */
  downloads: number;
  likes: number;
  views: number;
  /** Seconds since 1970, as the next two. */
  added: number;
  /** When its author last posted an update of it, or added it. */
  refreshed: number;
  /** When anything about it last changed. */
  updated: number;
  /** The site shows it only behind a warning. */
  mature: boolean;
  /** It is a stage, not a skin. */
  stage?: boolean;
  /** What our own check of the mod's file found (checked.rs), null when it isn't known. */
  checked: ListingChecked | null;
};

/** Every costume plays online; some do; they play offline only; none can be used. */
export type ListingChecked = "verified" | "partly" | "offline" | "unusable";

export type ListingPage = {
  items: ListingItem[];
  more: boolean;
  /** There is a list of checked mods. */
  checked: boolean;
};

/** By downloads (`popular`), likes, views, the date added, the last update, or the name. */
export type ListingSort = "popular" | "liked" | "viewed" | "new" | "updated" | "name";

/** Which entries the Install list has, and in which order. */
export type ListingQuery = {
  /** gmCharacterKind; null: every fighter. */
  kind: number | null;
  /** Only names with this in them. */
  search: string;
  sort: ListingSort;
  /** Only what the site has featured. */
  featured: boolean;
  /** Only those added since (seconds since 1970). */
  since: number | null;
  /** Only these sites' (the skins' list). Absent or none: every one's. Our own server's come before the others. */
  sources?: ListingSource[];
};

/** A mod file of this machine, looked at for putting it on our server. `fighter`: its first skin's (gmCharacterKind). */
export type CheckedFile = LookedMod & {
  name: string;
  bytes: number;
  costumes: number;
  online: number;
  offline: number;
  fighter: number | null;
};

/** It may be enabled (library.rs SkinChecks::usable): not refused and it fits (before the packaging tool: the
 * fighter's own skeleton, and it fits). */
export const skinUsable = (skin: LibrarySkin) =>
  skin.checks.verdict
    ? skin.checks.verdict !== "refused" && skin.checks.fits
    : skin.checks.bones === "same" && skin.checks.fits;

/** It plays online (library.rs SkinChecks::online): exactly the stock skeleton, sizes within online play's. */
export const skinOnline = (skin: LibrarySkin) => skin.checks.verdict === "safe";

export type AboutMod = {
  /** The page of who made it. */
  authorPage: string | null;
  /** What they wrote about it: HTML, as the site has it (only ever shown as text: description_blocks.ts). */
  description: string;
  /** Everyone it credits, in its author's own groups ("Key Authors", "Original Authors"). */
  credits: CreditGroup[];
};

export type CreditGroup = { name: string; people: CreditedPerson[] };

/** `role`: what they did ("" when it doesn't say); `page`: theirs on the site, which many have none of. */
export type CreditedPerson = { name: string; role: string; page: string | null };

export type SkinsApi = {
  /** How many costumes `kind` has on the character select screen (0: none, or no card). */
  slotCount(kind: number): Promise<number>;
  preview(req: SkinPreviewRequest): Promise<SkinPreviewResult>;
  /** The tab closed: the preview's Dolphin goes. */
  stopPreview(): Promise<void>;
  /** The HD textures of each game that has them, installed or not. */
  hdTextures(): Promise<HdTexturesState[]>;
  installHdTextures(build: string): Promise<void>;
  cancelHdTextures(build: string): Promise<void>;
  removeHdTextures(build: string): Promise<void>;
  setHdTextures(build: string, on: boolean): Promise<void>;
  /** The player's own texture packs. */
  texturePacks(): Promise<TexturePack[]>;
  setTexturePack(pack: TexturePack, on: boolean): Promise<void>;
  removeTexturePack(pack: TexturePack): Promise<void>;
  onHdTexturesProgress(handle: (build: string, progress: HdTexturesProgress) => void): () => void;
  /** The library, in the order added. */
  library(): Promise<Library>;
  /**
   * Brings in files or folders, whatever is in them (ppo-skins bring_in.rs): costume files and textures that repaint a
   * costume become skins, other textures a texture pack of `build`, stages the Stages tab's and songs the Music tab's
   * (`from`'s own first).
   */
  importFiles(paths: string[], build: string, from: ImportFrom): Promise<Imported>;
  /** Turns a skin on in Project+ as an extra costume, or off. */
  enableSkin(sha256: string, on: boolean): Promise<Library>;
  removeSkin(sha256: string): Promise<Library>;
  /** The other Brawl builds installed. */
  builds(): Promise<BrawlBuild[]>;
  /**
   * Whether each skin may show online in `build` (not Project+), by sha256: in the place of the costume it replaces, or
   * would. Those that can't be used there are left out. `places`: how many of the build's costumes each may replace.
   */
  buildOnline(build: string): Promise<{ online: Record<string, boolean>; places: Record<string, number> }>;
  /** What the other players see the skin as in Project+: the costume of CSS slot `slot`, absent the default. */
  setFallback(sha256: string, slot?: number): Promise<Library>;
  /** The costumes of `build` a skin may replace. */
  replaceSlots(sha256: string, build: string): Promise<ReplaceSlot[]>;
  /**
   * Puts a skin in the place of a costume of `build` (`no` absent: the best one; Project+ needs one), or takes it off
   * that build.
   */
  replaceCostume(sha256: string, build: string, on: boolean, no?: number): Promise<Library>;
  /**
   * Turns skins on or off in a build, Project+ too. On: as many as it has room for, in their order; none takes another
   * skin's place.
   */
  turnSkins(shas: string[], build: string, on: boolean): Promise<Library>;
  /** Removes these skins. */
  removeSkins(shas: string[]): Promise<Library>;
  /** The pictures of these skins, of the library or of a mod looked at (its `key`). */
  skinPictures(shas: string[], looked?: string): Promise<Record<string, SkinPictures>>;
  /** Gives a skin a picture out of a file (PNG or JPEG). */
  setPicture(sha256: string, kind: PictureKind, path: string): Promise<Library>;
  /** Takes the player's picture off a skin: it has the one it came with again, or none. */
  resetPicture(sha256: string, kind: PictureKind): Promise<Library>;
  /**
   * Makes these pictures of these skins; each skin's come to `onPicturesMade`. `auto`: the player didn't
   * ask for them now, so they wait while a game is open.
   */
  makePictures(wanted: { sha256: string; kinds: PictureKind[] }[], auto?: boolean): Promise<void>;
  /** These are no longer wanted: `onPicturesMade` isn't told of a skin with none left. */
  cancelPictures(wanted: { sha256: string; kinds: PictureKind[] }[]): Promise<void>;
  /** A skin has the pictures asked for (`made` false: they could not be made). */
  onPicturesMade(handle: (sha256: string, made: boolean) => void): () => void;
  disk(): Promise<SkinsDisk>;
  /** Deletes `SkinsDisk.cache`. */
  clearCache(): Promise<void>;
  /** The Install list, page from 1. */
  listing(query: ListingQuery, page: number): Promise<ListingPage>;
  /** How often these entries (by id) were downloaded. */
  listingDownloads(ids: string[]): Promise<Record<string, number>>;
  /** What the site a mod is from says of it (`id`: `ListingItem.id`). */
  aboutMod(id: string): Promise<AboutMod>;
  /** The mod with this id, as the list has it. */
  listingItem(id: string): Promise<ListingItem>;
  /** Checks a mod file of this machine as an install would, without installing it. */
  checkFile(path: string): Promise<CheckedFile>;
  /** Downloads and checks an entry without installing it. */
  lookAtListing(item: ListingItem): Promise<LookedMod>;
  /** Installs an entry; `shas`: only these of its skins. Null: it was cancelled. */
  installListing(item: ListingItem, shas?: string[]): Promise<ImportResult | null>;
  /** Stops the entry's install. */
  cancelListing(item: ListingItem): Promise<void>;
  /** An entry looked at or installed is this far (0..1; null: it failed or was cancelled). */
  onListingProgress(handle: (source: ListingSource, id: string, progress: number | null) => void): () => void;
  /** Brings in a link the same way (GameBanana, SSBM Nucleus, MediaFire, Dropbox, Drive, a file's). */
  importLink(url: string, build: string, from: ImportFrom): Promise<Imported>;
  /** The thumbnails made of these skins (data: URLs); the others are made, these first, each coming to `onThumbnail`. */
  thumbnails(shas: string[]): Promise<Record<string, string>>;
  onThumbnail(handle: (sha256: string, url: string | null) => void): () => void;
};
