/** The parts of the Skins page that a profile has (docs/design/skin-profiles.md). */
export type ProfilePart = "skins" | "textures" | "stages" | "music";

/** What is on in a profile: the skins and stages by their sha256, the texture packs, the player's songs. */
export type ProfileOn = { skins: string[]; textures: string[]; stages: string[]; songs: string[] };

export type Profile = {
  id: string;
  name: string;
  on: ProfileOn;
  /** What of it is on in Project+. */
  pplus: ProfileOn;
};

export type ProfilesState = { current: string; profiles: Profile[] };

/** After a change: the profiles, and what could not be turned on. */
export type ProfilesChanged = { state: ProfilesState; failed: string[] };

/** What an export has of a part: how many, and how many of them are files of the player's own, of how many bytes. */
export type ExportCount = { count: number; own: number; bytes: number };
export type ExportAbout = Record<ProfilePart, ExportCount>;

export type ProfileParts = Record<ProfilePart, boolean>;

/** What a profile's file has: of each part how many, and how many of them are here already. */
export type SharedProfile = {
  name: string;
  /** The games whose HD textures it has on and that aren't installed, and their size. */
  hd?: { game: string; size: number }[];
} & Record<ProfilePart, { count: number; here: number }>;

export type ImportedProfile = {
  state: ProfilesState;
  /** What can't be had any more. */
  failed: { name: string; why: string }[];
  /** What there was no room for: names, or why. */
  leftOff: string[];
  /** The games whose HD textures it wants and that aren't installed. */
  hd: string[];
};

/** How far an import is: files, and how much of all of it (0 to 1). */
export type ProfileProgress = { done: number; total: number; part: number };

export type ProfilesApi = {
  state(): Promise<ProfilesState>;
  /** A new one, which is on then: a copy of `from`, or with nothing on. */
  create(from?: string): Promise<ProfilesChanged>;
  switchTo(id: string): Promise<ProfilesChanged>;
  rename(id: string, name: string): Promise<ProfilesChanged>;
  remove(id: string): Promise<ProfilesChanged>;
  exportAbout(id: string): Promise<ExportAbout>;
  /** Asks where to save it. `files`: with the player's own files, as a zip. Null: cancelled. */
  exportTo(id: string, parts: ProfileParts, files: boolean): Promise<string | null>;
  /** The profile in a file; null: it is something else. */
  look(path: string): Promise<SharedProfile | null>;
  /** `name`: as a new profile; without, into the one that is on. Null: cancelled. */
  importFrom(path: string, parts: ProfileParts, name?: string): Promise<ImportedProfile | null>;
  cancelImport(): Promise<void>;
  onProgress(handle: (progress: ProfileProgress) => void): () => void;
};
