// The training pack, P+ Training Mode Mod (src-tauri/crates/project_punch; it replaced Project Punch): what
// Home's lab button, its dialog and Settings > Add-ons show.

import type { EmissaryFallback } from "../emissary/types";

export const PROJECT_PUNCH_REPO_URL = "https://github.com/skierrz/pplus-training-mode";
export const PROJECT_PUNCH_AUTHOR = "skierrz";

export type ProjectPunchRelease = {
  /** The build's version (`v1.0.1-pre4`). */
  version: string;
  assetName: string;
  url: string;
  /** The zip's size in bytes. */
  size: number;
  /** The zip's sha256. */
  sha256: string | null;
};

export type ProjectPunchFile = { path: string; sha256: string; size: number };

export type ProjectPunchJob = {
  kind: "install" | "update";
  phase: "download" | "card";
  current: number;
  total: number;
};

export type ProjectPunchState = {
  /** `<netplay>/project-punch`. */
  folder: string;
  /** Its SD card (`<folder>/sd.raw`). */
  cardPath: string;
  installed: {
    version: string;
    /** "tmm"; null on a card an older launcher made for Project Punch (the update replaces it). */
    pack: "tmm" | null;
    cardBytes: number;
    pplusRelease: string;
    bootsToTraining: boolean;
    installedAt: string;
  } | null;
  /** The build to install: the games catalog's pin, else the launcher's own; null until read. */
  latest: ProjectPunchRelease | null;
  /** Why the latest release is unknown. */
  latestError: string | null;
  /** The next download makes the card (none yet, or one from another Project+ release). */
  needsCard: boolean;
  /** Installed, its card is current, and it is the latest release (or the latest is unknown). */
  upToDate: boolean;
  /** What the next Download / Update fetches: the release zip (the card copy is made on this PC). */
  downloadBytes: number;
  /** A download running (it goes on while the dialog is closed). */
  job: ProjectPunchJob | null;
  /** Its game is open. */
  running: boolean;
  /** The last download's error. */
  error: string | null;
};

/** Where a practiced replay stops for you to play on: its frame (from its first) and who you are (port 1-4). */
export type PracticeStart = { frame: number; port: number };

export interface ProjectPunchService {
  getState(refresh?: boolean): Promise<ProjectPunchState>;
  /** Download or update; resolves when done (errors reject; Cancel rejects too). */
  install(): Promise<ProjectPunchState>;
  cancel(): Promise<void>;
  remove(): Promise<void>;
  /** Starts it where Play plays; `emissaryFallback`: EmissaryRecomp is chosen but Dolphin plays it (why).
   * `replay`: a .brep on this computer, played at once with takeover (Practice in Training); `start`: from there
   * (the replay viewer's Play from here), else from its first frame. A card behind
   * the pinned build is updated first; `cancelled`: that update was cancelled and nothing started. */
  play(replay?: string, start?: PracticeStart): Promise<{ emissaryFallback?: EmissaryFallback; cancelled?: boolean }>;
  onState(handle: (state: ProjectPunchState) => void): () => void;
}
