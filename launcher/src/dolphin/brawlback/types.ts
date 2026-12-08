// Brawlback crossplay (docs/design/brawlback-crossplay.md): the launcher signs in to Brawlback's
// matchmaking with the player's Brawlback account, downloads Brawlback's own Dolphin as an add-on,
// and searches there while the game searches Unranked in ours. The first match found cancels the
// other search. A Brawlback match is played in Brawlback's Dolphin, on Project+'s unchanged card.

export const BRAWLBACK_NAME = "Brawlback";
export const BRAWLBACK_SITE_URL = "https://brawlback.gg";

/**
 * The delay, buffer frames and maximum ping of Brawlback's matches (Settings `brawlbackDelay`, `brawlbackBuffer`,
 * `brawlbackMaxPing`), with the choices Brawlback's own client offers (v1.0.2 MainView/shared.tsx: Delay 0-10f,
 * Rollback 1-10f, Maximum ping 75-300 ms, 150 by default). Null = their Dolphin picks it (from the ping).
 */
export type BrawlbackLatency = {
  /** Frames of input delay (the ticket's `input_delay_override`; not part of the session fingerprint). */
  delay: number | null;
  /** Frames the session may roll back (`rollback_window_override`, proposed to the server, settled per match). */
  buffer: number | null;
  /** The connection check declines a candidate above this. */
  maxPing: number;
};
export const BRAWLBACK_DELAY_CHOICES: readonly number[] = Array.from({ length: 11 }, (_, frames) => frames);
export const BRAWLBACK_BUFFER_CHOICES: readonly number[] = Array.from({ length: 10 }, (_, index) => index + 1);
export const BRAWLBACK_MAX_PING_CHOICES: readonly number[] = [75, 100, 125, 150, 175, 200, 250, 300];
/** Brawlback's own default for the highest ping a match may have. */
export const BRAWLBACK_DEFAULT_MAX_PING_MS = 150;
/** Brawlback's releases: its client, its Dolphin and its game configs in one zip per platform. */
export const BRAWLBACK_REPO = "Brawlback-Team/brawlback-client";

/** The player's Brawlback account, as Brawlback's server names it. */
export type BrawlbackAccount = {
  id: string;
  username: string;
  displayName: string;
  avatarUrl: string | null;
};

/** One download or copy in progress (bytes). */
export type BrawlbackJob = {
  /**
   * dolphin: Brawlback's Dolphin from its release, the first time. update: a newer release of it
   * over the installed one (looked for before every search, installed by itself). card: Project+'s unchanged SD card (copied from
   * the one on this PC when that is byte for byte the release's, downloaded otherwise).
   * disc: reading the Brawl disc image for its MD5.
   * game: another game's files for a room (vanilla Brawl's SD card, out of Brawlback's release).
   */
  kind: "dolphin" | "update" | "card" | "disc" | "game";
  phase: "download" | "unpack" | "copy" | "verify";
  current: number;
  total: number;
};

/**
 * Whether the Settings disc plays with Brawlback's players: its MD5 (as Dolphin's Verify computes
 * it, so an RVZ of a good dump counts) must be one of the discs Brawlback's Project+ config lists.
 * `none`: no disc in Settings > Game. `unknown`: not read yet. `checking`: being read (job).
 * `unlisted`: read, and not one of them (a scrubbed image such as WBFS, or another dump).
 */
export type BrawlbackDiscStatus = "none" | "unknown" | "checking" | "listed" | "unlisted";

/** Where the link to Brawlback's server stands. */
export type BrawlbackConnection = "off" | "connecting" | "online" | "retrying";

/** The search on Brawlback's side. `checking`: a candidate opponent is being pinged. */
export type BrawlbackQueue = "idle" | "searching" | "checking";

/** A match Brawlback's matchmaking made, played in Brawlback's Dolphin. */
export type BrawlbackMatch = {
  id: string;
  /** The other player(s), by their Brawlback display names. */
  opponents: string[];
  /**
   * closing: our own game is closing first (one controller adapter, one game at a time).
   * starting: Brawlback's Dolphin is starting. connecting / synchronizing: what it reports.
   * playing: the game runs.
   */
  phase: "closing" | "starting" | "connecting" | "synchronizing" | "playing";
};

/**
 * Whether this launcher can play a Brawlback room's game. `setUp`: Brawlback's set-up is not done
 * (no account, its Dolphin, the card or a disc). `download`: the game's files are a download away
 * (vanilla Brawl's SD card, ~400 MB): joining gets them first. `no`: a game this launcher has no
 * way to start (another disc, or a game config of the host's own).
 */
export type BrawlbackRoomPlayable = "yes" | "setUp" | "download" | "no";

/** A room on Brawlback's side (its "lobbies"): any game its Dolphin plays, 2 to 4 players. */
export type BrawlbackRoom = {
  id: string;
  name: string;
  /** Brawlback's key for the game (`project-plus`, `brawl`, `dolphin:<disc>`, a config's own). */
  game: string;
  /** The game's name: ours for the games we know, else as the host's client named it. */
  gameName: string;
  players: number;
  maxPlayers: number;
  /** It asks for a password. */
  locked: boolean;
  playable: BrawlbackRoomPlayable;
};

/** The room the player is in. Its host starts the game; then it is a match (`match`). */
export type BrawlbackJoinedRoom = BrawlbackRoom & {
  members: { id: string; name: string; host: boolean; me: boolean }[];
};

/**
 * What stands between the player and crossplay, first one first (the card's state):
 * `unsupported` this platform has no Brawlback release; `signedOut` no Brawlback account connected;
 * `signingIn` the browser is open; `needsDolphin` / `needsCard` not downloaded (or a job runs:
 * `job`); `needsDisc` no disc, or it is not read yet; `discUnlisted` the disc is not one Brawlback
 * pairs; `outdated` Brawlback's latest Dolphin does not take this launcher's tickets (Brawlback
 * changed something: a launcher update has to follow; `error` has its Dolphin's own words);
 * `off` the player turned crossplay off; `ready` Unranked searches both.
 */
export type BrawlbackStatus =
  | "unsupported"
  | "signedOut"
  | "signingIn"
  | "needsDolphin"
  | "needsCard"
  | "needsDisc"
  | "discUnlisted"
  | "outdated"
  | "off"
  | "ready";

export type BrawlbackState = {
  status: BrawlbackStatus;
  /** `<netplay>/brawlback`. */
  folder: string;
  account: BrawlbackAccount | null;
  /** Brawlback's Dolphin: the installed release, and the latest one when known. */
  dolphin: {
    installed: { version: string; bytes: number } | null;
    latest: { version: string; downloadBytes: number } | null;
  };
  /** Project+'s unchanged card is in place and verified. */
  cardReady: boolean;
  /** What the card still needs on disk (0 once in place). */
  cardBytes: number;
  disc: { status: BrawlbackDiscStatus; md5: string | null };
  /** The running download, copy or disc read; the set-up runs them one after another. */
  job: BrawlbackJob | null;
  /** The player's switch (Settings `brawlbackCrossplay`): Unranked also searches Brawlback. */
  enabled: boolean;
  connection: BrawlbackConnection;
  /** Players online on Brawlback's side, when its server said. */
  online: number | null;
  queue: BrawlbackQueue;
  match: BrawlbackMatch | null;
  /**
   * Brawlback's rooms, while a page lists them (`watchRooms`): null when nobody asked, the player
   * is not signed in, or its server has not answered yet.
   */
  rooms: BrawlbackRoom[] | null;
  /** The room the player is in, until they leave, it closes or its game starts. */
  room: BrawlbackJoinedRoom | null;
  /** The last failure (sign-in, a download, the server), in its own words. */
  error: string | null;
};

export interface BrawlbackService {
  getState(): Promise<BrawlbackState>;
  /**
   * Opens Brawlback's sign-in page in the browser and waits for it; then downloads what is missing
   * (its Dolphin, the card) and reads the disc. Resolves once signed in (the set-up goes on by
   * itself, in `job`); rejects when the sign-in fails or is cancelled.
   */
  connect(mode?: "sign-in" | "sign-up"): Promise<BrawlbackState>;
  /** Stops waiting for the browser (a sign-in that was never finished). */
  cancelConnect(): Promise<void>;
  /** Signs out of Brawlback. What was downloaded stays (remove deletes it). */
  disconnect(): Promise<void>;
  /** Runs the set-up again after a failure (or after the disc changed). */
  setUp(): Promise<void>;
  /** Stops the running download or copy. */
  cancelJob(): Promise<void>;
  /** Deletes Brawlback's Dolphin and the card copy. */
  remove(): Promise<void>;
  /**
   * A page that lists Brawlback's rooms is open (true) or closed (false): while one is, the
   * launcher stays connected to Brawlback's server and keeps `rooms` fresh. Nothing happens for a
   * player who is not signed in.
   */
  watchRooms(watching: boolean): Promise<void>;
  /**
   * Joins a room (`password` for a locked one). Resolves once in it (`room`); rejects with the
   * server's reason (full, wrong password, gone) or when its game can't be played here. A room
   * whose game needs a download gets it first (`job`), then joins.
   */
  joinRoom(id: string, password?: string): Promise<void>;
  leaveRoom(): Promise<void>;
  onState(handle: (state: BrawlbackState) => void): () => void;
}
