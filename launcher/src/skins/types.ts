// The Skins tab (docs/design/skins.md): previews of a fighter's costumes rendered by the game, and
// the Project+ HD texture pack.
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
  /** Made ahead while the tab is open: no video comes back, and it gives way to a pick. */
  prefetch?: boolean;
};

/** A preview's video (its MP4's bytes), or why there is none. */
export type SkinPreviewResult = { ok: true; video: Uint8Array<ArrayBuffer> } | { ok: false; error: string };

export type HdTexturesProgress = {
  state: "idle" | "installing" | "error";
  current: number;
  total: number;
  error?: string;
};

export type SkinsApi = {
  /** How many costumes `kind` has on the character select screen (0: none, or no card). */
  slotCount(kind: number): Promise<number>;
  preview(req: SkinPreviewRequest): Promise<SkinPreviewResult>;
  hdTexturesState(): Promise<HdTexturesState & { progress: HdTexturesProgress }>;
  installHdTextures(): Promise<void>;
  cancelHdTextures(): Promise<void>;
  removeHdTextures(): Promise<void>;
  setCustomTextures(on: boolean): Promise<void>;
  onHdTexturesProgress(handle: (progress: HdTexturesProgress) => void): () => void;
};
