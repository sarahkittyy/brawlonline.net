import type { ChatKeyPress } from "@common/chat_key";
import type { HighlightListView, HighlightPlayItem } from "@replays/highlights/types";

import type { SyncedDolphinSettings } from "./config/config";
import type { EmissaryFallback } from "./emissary/types";
import type { RoomVisibility } from "./hand_off_target";
import type { DolphinVersionResponse } from "./install/fetch_latest_version";
import type { RoomHandOffResult } from "./room_handoff";

/** A game's look on a game switch's banner (docs/design/game-switch.md §4.8): its chip's picture and colour. */
export type SearchGameLook = {
  /** Its picture's address, as its chip shows it (a catalog picture, a disc's box art, Project+'s logo). */
  art?: string;
  /** Its chip's colour, "#rrggbb". */
  color?: string;
};

export type ReplayCommunication = {
  /**
   * Ours, `highlights`: the queue's replays from each item's startFrame to its endFrame (ReplayPlayback.h);
   * `render`: the same, written to `output` (an MP4) by the render Dolphin (dolphin_base's render_queue.rs).
   */
  mode: "normal" | "mirror" | "queue" | "highlights" | "render"; // default normal
  output?: string;
  /** Ours, `render`: the video's height (Settings > Clips). */
  height?: number;
  replay?: string; // path to the replay if in normal or mirror mode
  startFrame?: number; // when to start watching the replay
  endFrame?: number; // when to stop watching the replay
  commandId?: string; // random string, doesn't really matter
  outputOverlayFiles?: boolean; // outputs gameStartAt and gameStation to text files (only works in queue mode)
  isRealTimeMode?: boolean; // default false; keeps dolphin fairly close to real time (about 2-3 frames); only relevant in mirror mode
  shouldResync?: boolean; // default true; disables the resync functionality
  rollbackDisplayMethod?: "off" | "normal" | "visible"; // default off; normal shows like a player experienced it, visible shows ALL frames (normal and rollback)
  gameStation?: string;
  queue?: ReplayQueueItem[];
  /** Ours: play a replay recorded with another version anyway (the player was asked). */
  playAnyway?: boolean;
  /**
   * Ours: a skin preview's made-up replay (skins/preview_replay.ts): the game's own state plays, nothing of a
   * recording is applied or compared (ReplayPlayback.h).
   */
  preview?: boolean;
  /**
   * Ours, `mirror` (spectating, docs/design/spectating.md §6.2): `queue` is the live stream's games, still growing
   * (games are only added at its end, under the same commandId); `streamOver` once no more come; at its end, with
   * `closeOnEnd`, Dolphin counts down and asks to be closed (status `close`), else it shows `banner`.
   */
  streamOver?: boolean;
  closeOnEnd?: boolean;
  banner?: string;
  /**
   * Ours, `mirror` with Auto play: at the stream's end Dolphin counts down "Next game in N s." (its X stays on the
   * game, clip mode holds it), then says `next` in its status, and the launcher plays the newest live game.
   */
  autoPlay?: boolean;
  /**
   * Ours: the stars on the seek bar. `highlights` from a list (highlight_playlist.ts): the list's of that replay; a
   * replay played (`normal` / `queue`, the replays crate's highlights/replay_marks.rs): its highlights, hotkey clips and manual clips, each with
   * the replay's `path`.
   */
  marks?: PlaybackMark[];
  /** Ours: the overlay's list buttons. */
  nav?: HighlightListView["nav"];
};

/** A star on the playback Dolphin's seek bar (`path`: only on that replay of the request). */
export type PlaybackMark = HighlightListView["marks"][number] & { path?: string };

/**
 * The launcher's side of the playback Dolphin's seek bar (`<comm file>.overlay.json`, ReplayPlayback.h): the
 * launcher's colour, and the renders asked for from its clip mode, as they go.
 */
export type PlaybackOverlayFile = {
  /** "#rrggbb". */
  accent?: string;
  /** "#rrggbb": clip mode's colour, opposite the accent (theme_color.ts clipColorOf). */
  clip?: string;
  toasts: PlaybackOverlayToast[];
  /** The replay Training Mode can play: while it is the one playing, the bar has Play from here. */
  training?: string;
};
export type PlaybackOverlayToast = {
  /** The render job; the replay (as Dolphin asked for it) and its frames: a star's row shows its state. */
  id: string;
  path: string;
  startFrame: number;
  endFrame: number;
  label: string;
  text: string;
  /** 0..1 */
  progress: number;
  state: "queued" | "rendering" | "done" | "error";
  /** Still shown at the top right (a finished one for a few seconds). */
  toast: boolean;
  /** Done: its folder button opens the file explorer at the video (status `showRender`). */
  folder: boolean;
};

/**
 * The playback status events of the netplay game's room watch (dolphin_base's room_watch_files.rs): only its clips' fields
 * (`savedClips`, `renderRequests`, `showRender`) and `run`.
 */
export const ROOM_WATCH_INSTANCE_ID = "room-watch";

/** What the playback Dolphin writes to `<comm file>.status.json` (Core/Rollback/ReplayPlayback.h). */
export type ReplayPlaybackStatus = {
  commandId?: string;
  /** Room watch's (ROOM_WATCH_INSTANCE_ID): the netplay game's run, whose `seq`s count from 1. */
  run?: string;
  /** `between`: a spectated set's next game is coming; `close`: a spectated stream's end asks to be closed. */
  /** `seeking`: highlights, on the way to the clip's first frame (a fast-forward). */
  /** `next`: Auto play's countdown at a spectated stream's end ran out: the launcher plays the next live game. */
  state?: "idle" | "loading" | "waiting" | "seeking" | "playing" | "between" | "ended" | "close" | "next" | "error";
  replay?: string;
  error?: string;
  needsPlayAnyway?: boolean;
  /** Which of the request's replays (or highlights) plays, of how many. */
  index?: number;
  count?: number;
  /** The session's frame (the last one run). */
  frame?: number;
  first_frame?: number;
  last_frame?: number;
  /** Highlights: the playing one's frames, and the frame its fast-forward started from (-1: not yet). */
  highlights?: boolean;
  clipStart?: number;
  clipEnd?: number;
  seekFrom?: number;
  /** Rendering (`render`): the file, the clips written to it so far, and its frames. */
  render?: boolean;
  output?: string;
  rendered?: number;
  framesWritten?: number;
  /**
   * Manual clips saved in this Dolphin's run (the seek bar's Clip, then "Save as highlight"): the
   * replay (a spectated game's file too) and its frames. The launcher keeps each once
   * (replays/highlights/manual_clips.ts).
   */
  savedClips?: { path: string; startFrame: number; endFrame: number }[];
  /**
   * Clip mode's Render (w/ Music) / Render (No Music) in this Dolphin's run (`seq` from 1): each clip is in
   * `savedClips` too; the launcher renders each once (renderer/lib/dolphin/use_playback_overlay.ts).
   */
  renderRequests?: {
    seq: number;
    path: string;
    startFrame: number;
    endFrame: number;
    music: boolean;
    /** False: a star's highlight playing (not saved as a Manual Clip); else clip mode's (saved first). */
    clip?: boolean;
    /** What the toast calls it ("Clip 2:13 - 2:20 (7 s)", Dolphin's clip mode wording). */
    label?: string;
  }[];
  /** A finished render's folder button, the last one clicked (`seq` from 1 for the Dolphin's run). */
  showRender?: { seq: number; id: string };
  /** The replay playing, and the build it was played on (INFO's `gameBuild`, "" for none). */
  armedReplay?: { path: string; gameBuild: string };
  /**
   * Play from here, the last one clicked (`seq` from 1 for the Dolphin's run): Training Mode at `frame` (from the
   * replay's first), playing as `port` (1-4).
   */
  trainingRequest?: { seq: number; path: string; frame: number; port: number };
  /** Auto play's countdown at a spectated stream's end: the seconds left. */
  nextIn?: number;
  /**
   * A list's highlights (`nav` asked for), each counted from 1 for the commandId: a list button that
   * needs another replay ("<<", ">>", or "<" / ">" past this replay's stars) at the frame shown, and
   * the last star (or "<" / ">") Dolphin played itself.
   */
  navRequest?: { seq: number; action: "prevReplay" | "prevClip" | "nextClip" | "nextReplay"; frame: number };
  highlightPick?: { seq: number; startFrame: number; endFrame: number };
  /** Spectator chat (the spectate crate's spectator_chat.rs): what the spectator did in the window, for the launcher to do. */
  chat?: SpectatorChatOutbox;
};

/**
 * Spectator chat (docs/spectate-protocol.md §4.1): the launcher writes `<comm>.chat.json` for the playback
 * Dolphin's chat window. No file, or no `stream`: no spectator chat.
 */
export type SpectatorChatFile = {
  stream: string;
  you: string;
  /** The stream ended: the lines stay, nothing more can be sent. */
  over: boolean;
  count: number;
  spectators: { uid: string; name: string; code: string }[];
  /** Oldest first; `id`s are the launcher's, increasing. A notice is the launcher's (a send refused). */
  lines: ({ id: number; uid: string; name: string; code: string; text: string } | { id: number; notice: string })[];
  hidden: string[];
  /** The outbox items taken (sent, or refused with a notice), of Dolphin's run `run`. */
  done?: { run: string; seq: number };
};

/**
 * The chat's Spectators window (`<comm>.spectators.json`): who watches, as far as it was loaded a page at a time
 * (`GET /v1/live/{id}/spectators`); `more` while there are more pages.
 */
export type SpectatorListFile = {
  stream: string;
  count: number;
  names: { uid: string; name: string; code: string }[];
  more: boolean;
};

/**
 * Spectator chat: Dolphin's outbox in its status, one `run` per Dolphin process, `seq` increasing in it. `list`:
 * the Spectators window was opened (`first`: load its first page again) or scrolled to its end (`next`).
 */
export type SpectatorChatOutbox = {
  run: string;
  out: ({ seq: number; stream: string } & (
    | { send: string }
    | { hide: string; hidden: boolean }
    | { report: number }
    | { list: "first" | "next" }
  ))[];
};

/**
 * Rendering highlights to video (dolphin_base's render_queue.rs): `names[i]` is item i's file name (no folder or
 * extension); a `combo` is one file of all the items, named `names[0]`. `music`: off renders with
 * P+'s Music Off.
 */
export type RenderRequest = {
  items: HighlightPlayItem[];
  names: string[];
  music: boolean;
  combo: boolean;
  /** Each item is its whole match (the replays list's Render to video): its frames are ignored and read from the file. */
  wholeMatch?: boolean;
};

/** A render job (one file) and how far it is. */
export type RenderJobInfo = {
  jobId: string;
  /** The file's name (sanitized), and its path once it was chosen. */
  name: string;
  output: string | null;
  /** The replays it renders from. */
  paths: string[];
  /** A whole match (RenderRequest.wholeMatch), not highlights. */
  wholeMatch: boolean;
  /** Its clips, and the one being rendered (1-based; 0 before the first). */
  clips: number;
  clip: number;
  music: boolean;
  /** The video's height. */
  resolution: number;
  release: string | null;
  state: "queued" | "starting" | "rendering" | "done" | "error" | "cancelled";
  /** 0..1 */
  progress: number;
  error?: string;
};

/** What a render request did: queued its jobs, or (as a play request) needs a Project+ release first. */
export type RenderResult =
  | { status: "queued"; jobs: RenderJobInfo[] }
  | Exclude<ReplayPlayResult, { status: "playing" }>;

/**
 * What playing replays needs, from the Project+ release they were recorded on (docs/design/
 * pplus-versions.md): `play` them (on their release's card, or the launcher's own: release null), or
 * that release's files first (`needs-files`), or not at all with this launcher (`unplayable`).
 * A request mixing releases plays the first replay's release only (`skipped` others).
 */
/** A replay played from the Replays tab's list: its request's id and the list's buttons. */
export type ReplayListPlay = { commandId: string; nav: HighlightListView["nav"] };

export type ReplayPlayResult =
  | { status: "playing"; release: string | null; skipped: number; skippedRelease?: string }
  | { status: "needs-files"; release: string; current: string; downloadBytes: number }
  // `mod`: a replay of a mod of Project+ (`release` is the mod's name). It plays on that mod's
  // card only, so not on the launcher's release either: no "play anyway" for it. `game`: mm's id
  // of a listed mod's build (the catalog may have it to download).
  | { status: "unplayable"; release: string; current: string; mod?: true; game?: string };

/** `auto`: on the replays' own release when it is ready; `current`: on the launcher's release anyway. */
export type ReplayPlayChoice = "auto" | "current";

/** An older Project+ release on this PC (Settings > Mod Versions, the replay version dialog). */
/** A failed prepare says why (`offline`, `card-unknown`, ...: PPlusVersionError's codes). */
export type PPlusPrepareResult = { ok: true; state: PPlusVersionInfo } | { ok: false; code: string; message: string };

export type PPlusVersionInfo = {
  release: string;
  current: boolean;
  playable: boolean;
  filesReady: boolean;
  cardReady: boolean;
  downloadBytes: number;
  filesBytes: number;
  cardBytes: number;
  /** How its files came here (dolphin_install's pplus_versions.rs `KeptNote`). */
  kept?: { reason: "update" | "replay" | "download" | "import"; at: string; to?: string };
};

/** How a prepare was asked for: from a replay (the replay dialog) or Settings > Mod Versions' Download. */
export type PPlusPrepareReason = "replay" | "download";

/** The Project+ releases on this PC: the launcher's, the older ones, and cards of others put aside. */
export type PPlusVersionsInfo = {
  current: string;
  states: PPlusVersionInfo[];
  /** The player's own card (on `current`) and the copy Play boots: their size (0: Project+ is not here). */
  currentCardBytes?: number;
  /** Cards of another release put aside next to the player's (`sd (Project+ v3.2.0).raw`): each is its release's. */
  asideCards?: { release: string; path: string; bytes: number }[];
};

export type PPlusPrepareProgressEvent = {
  type: DolphinEventType.PPLUS_PREPARE_PROGRESS;
  release: string;
  phase: "index" | "download" | "card";
  current: number;
  total: number;
};

export type ReplayQueueItem = {
  path: string;
  /** Ours, `mirror`: the rest of this live game won't come (its upload stopped): what's in the file is all of it. */
  cut?: boolean;
  startFrame?: number;
  endFrame?: number;
  gameStartAt?: string;
  gameStation?: string;
};

export const enum DolphinLaunchType {
  NETPLAY = "netplay",
  PLAYBACK = "playback",
}

export const enum DolphinUseType {
  PLAYBACK = "playback",
  SPECTATE = "spectate",
  CONFIG = "config",
  NETPLAY = "netplay",
}

export type PlayKey = {
  uid: string;
  playKey: string;
  connectCode: string;
  displayName: string;
  latestVersion?: string;
};

export const enum DolphinEventType {
  CLOSED = "CLOSED",
  DOWNLOAD_START = "DOWNLOAD_START",
  DOWNLOAD_PROGRESS = "DOWNLOAD_PROGRESS",
  DOWNLOAD_COMPLETE = "DOWNLOAD_COMPLETE",
  ERROR = "ERROR",
  /** The playback Dolphin's status changed (`<comm>.status.json`; for highlights' progress). */
  PLAYBACK_STATUS = "PLAYBACK_STATUS",
  /** An older Project+ release is downloaded or its card made (preparePPlusRelease). */
  PPLUS_PREPARE_PROGRESS = "PPLUS_PREPARE_PROGRESS",
  /** A render job was queued, moved on, finished or failed (dolphin_base's render_queue.rs). */
  RENDER_PROGRESS = "RENDER_PROGRESS",
}

/** A DLL Dolphin imports that Windows cannot load (dolphin_base's missing_dlls.rs). */
export type MissingDll = {
  name: string;
  /** Who imports it (a file beside Dolphin.exe, or Dolphin.exe itself). */
  importedBy: string;
  /** "missing": not found; "not-x64": found but not a 64-bit DLL. */
  problem: "missing" | "not-x64";
};

export const enum DolphinErrorType {
  NETWORK_ERROR = "NETWORK_ERROR",
  ROSETTA_REQUIRED = "ROSETTA_REQUIRED",
}

export type DolphinNetplayClosedEvent = {
  type: DolphinEventType.CLOSED;
  dolphinType: DolphinLaunchType.NETPLAY;
  exitCode: number | null;
  /** The run waited long for reads of the disc image: its drive is asleep, busy or failing. */
  slowDisc?: boolean;
};

export type DolphinPlaybackClosedEvent = {
  type: DolphinEventType.CLOSED;
  dolphinType: DolphinLaunchType.PLAYBACK;
  instanceId: string;
  exitCode: number | null;
  /** Closed by the launcher to start it again (on another Project+ release's card), not by the player. */
  replaced?: boolean;
};

export type DolphinDownloadStartEvent = {
  type: DolphinEventType.DOWNLOAD_START;
  dolphinType: DolphinLaunchType;
};

/**
 * The step a Dolphin download/progress event belongs to, so the Play button can name it. Slippi
 * had one step (its Dolphin download) and showed "Updating"; ours are:
 * - `installDolphin`: the bundled Dolphin copied into the netplay folder (bytes);
 * - `copyUserFolder`: development only, a new User folder seeded from the template (bytes);
 * - `downloadProjectPlus`, `verifyProjectPlus`, `extractProjectPlus`: P+'s release zip (bytes);
 * - `updateProjectPlus`: an installed SD card brought to a newer P+ release (bytes);
 * - `prepareSdCard`: the first Play's copy of the 2 GB SD card (bytes);
 * - `moveGameFiles`: Settings moving the netplay folder to another drive (bytes; nothing on one drive);
 * - `downloadGameFiles`: switched to a mod (the logo's menu), only P+'s launcher files and save template out of
 *   P+'s release zip (packed bytes; dolphin_install's pplus_boot_files.rs).
 */
export type DolphinSetupPhase =
  | "installDolphin"
  | "copyUserFolder"
  | "downloadProjectPlus"
  | "verifyProjectPlus"
  | "extractProjectPlus"
  | "updateProjectPlus"
  | "prepareSdCard"
  | "moveGameFiles"
  | "downloadGameFiles"
  /** EmissaryRecomp's update, downloaded before it plays (the sidebar says "Updating Emissary"). */
  | "updateEmissary";

export type DolphinDownloadProgressEvent = {
  type: DolphinEventType.DOWNLOAD_PROGRESS;
  dolphinType: DolphinLaunchType;
  progress: {
    current: number;
    total: number;
    /** Absent from Slippi-style events (Slippi's Dolphin download). */
    phase?: DolphinSetupPhase;
  };
};

export type DolphinDownloadCompleteEvent = {
  type: DolphinEventType.DOWNLOAD_COMPLETE;
  dolphinType: DolphinLaunchType;
  dolphinVersion: string | undefined;
};

export type DolphinNetworkErrorEvent = {
  type: DolphinEventType.ERROR;
  errorType: DolphinErrorType.NETWORK_ERROR;
  dolphinType: DolphinLaunchType;
};

export type DolphinRosettaRequiredEvent = {
  type: DolphinEventType.ERROR;
  errorType: DolphinErrorType.ROSETTA_REQUIRED;
  dolphinType?: DolphinLaunchType;
};

export type DolphinPlaybackStatusEvent = {
  type: DolphinEventType.PLAYBACK_STATUS;
  instanceId: string;
  status: ReplayPlaybackStatus;
};

export type DolphinRenderProgressEvent = {
  type: DolphinEventType.RENDER_PROGRESS;
  job: RenderJobInfo;
};

export type DolphinEventMap = {
  [DolphinEventType.CLOSED]: DolphinNetplayClosedEvent | DolphinPlaybackClosedEvent;
  [DolphinEventType.DOWNLOAD_START]: DolphinDownloadStartEvent;
  [DolphinEventType.DOWNLOAD_PROGRESS]: DolphinDownloadProgressEvent;
  [DolphinEventType.DOWNLOAD_COMPLETE]: DolphinDownloadCompleteEvent;
  [DolphinEventType.ERROR]: DolphinNetworkErrorEvent | DolphinRosettaRequiredEvent;
  [DolphinEventType.PLAYBACK_STATUS]: DolphinPlaybackStatusEvent;
  [DolphinEventType.PPLUS_PREPARE_PROGRESS]: PPlusPrepareProgressEvent;
  [DolphinEventType.RENDER_PROGRESS]: DolphinRenderProgressEvent;
};

export type DolphinEvent = DolphinEventMap[DolphinEventType];

/** What Settings > Dolphin's game files move did; `error` carries the reason to show. */
/**
 * What Play did: started the netplay Dolphin, or not because the SD card is on another Project+
 * release (`cardRelease`; "custom": its codes are no release's) than the launcher's (`release`;
 * dolphin_install's pplus_builds.rs).
 */
export type NetplayLaunchResult =
  /** `emissaryFallback`: Settings > Game says EmissaryRecomp, but Dolphin plays (why). */
  | { status: "started"; emissaryFallback?: EmissaryFallback }
  | { status: "wrongPPlusBuild"; cardRelease: string; release: string };

/**
 * A mod of Project+ started in the P+ online flow (DolphinManager.launchPlusFamilyDolphin): which
 * supported build it is (mm's id and its name), or `unsupported` when the build's SD card is not
 * a release mm lets play (dolphin_mods' plus_family.rs).
 */
export type PlusFamilyLaunchResult = { status: "started"; id: string; name: string } | { status: "unsupported" };

/**
 * Play of a mod the client is switched to (mods_playOnlineGame, the logo's game menu): started, or
 * `notSetUp` when none of the player's games in Other Games is a supported release of it.
 */
export type OnlineGameLaunchResult = PlusFamilyLaunchResult | { status: "notSetUp" };

/**
 * Settings > Dolphin's Brawl Online folder move (DolphinManager.moveMainFolder): where everything
 * is now, whether the replays moved (`kept`: a replay folder the player chose, or already there;
 * `failed`: they stay where they were, `replaysError` says why) and old folders some of whose
 * files could not be deleted.
 */
export type MainFolderMoveOutcome =
  | {
      action: "moved";
      folder: string;
      replays: "moved" | "kept" | "failed";
      replaysError: string | null;
      leftBehind: string[];
    }
  | { action: "cancelled" }
  | { action: "error"; message: string };

export type NetplayFocus = {
  /** The game's window is the one in front: false with no game open, null when it doesn't say. */
  focused: boolean | null;
  /** An Unranked or Ranked search runs in it: until it is connected to the opponent the server found. */
  searching: boolean;
};

export interface DolphinService {
  installRosetta(): Promise<{ exitCode: number }>;
  downloadDolphin(dolphinType: DolphinLaunchType): Promise<void>;
  /**
   * The Dolphin executable in use (configured or default), its User folder, the user.json path and
   * the netplay folder (where the game files are).
   */
  getDolphinPaths(
    dolphinType: DolphinLaunchType,
  ): Promise<{ executable: string; userFolder: string; playKeyFile: string; gameFilesFolder: string }>;
  /** Moves the game files and the launcher's replay folder into the Brawl Online folder `folder` (or one inside it). */
  moveMainFolder(folder: string): Promise<MainFolderMoveOutcome>;
  configureDolphin(dolphinType: DolphinLaunchType): Promise<void>;
  softResetDolphin(dolphinType: DolphinLaunchType): Promise<void>;
  hardResetDolphin(dolphinType: DolphinLaunchType): Promise<void>;
  openDolphinSettingsFolder(dolphinType: DolphinLaunchType): Promise<void>;
  storePlayKeyFile(key: PlayKey): Promise<void>;
  checkPlayKeyExists(key: PlayKey): Promise<boolean>;
  removePlayKeyFile(): Promise<void>;
  /** `list`: one replay of the Replays tab's list, with its place in it (highlight_nav.ts). */
  viewSlpReplay(files: ReplayQueueItem[], choice?: ReplayPlayChoice, list?: ReplayListPlay): Promise<ReplayPlayResult>;
  /**
   * Plays highlights (or L+R+Z clips) one after another in the playback Dolphin, each from its
   * startFrame to its endFrame; one of the replay already playing goes on in its running match.
   * Progress: PLAYBACK_STATUS events with this `commandId`.
   */
  playHighlights(
    items: HighlightPlayItem[],
    commandId: string,
    choice?: ReplayPlayChoice,
    list?: HighlightListView,
  ): Promise<ReplayPlayResult>;
  /** The list changed while its highlight plays: the same request (`commandId`) with its new stars and count, if Dolphin is open. */
  updateHighlightList(item: HighlightPlayItem, commandId: string, list: HighlightListView): Promise<void>;
  /**
   * Renders highlights to video in the Clips folder (Settings > Clips), with no Dolphin window:
   * queued jobs, their progress as RENDER_PROGRESS events. `choice` as for playing (Project+ versions).
   */
  /** The playback Dolphin's seek bar, the launcher's side: its colour and the renders asked for from it. */
  setPlaybackOverlay(overlay: PlaybackOverlayFile | null): Promise<void>;
  renderHighlights(request: RenderRequest, choice?: ReplayPlayChoice): Promise<RenderResult>;
  /** Stops a render job (a finished file is kept). */
  cancelRender(jobId: string): Promise<void>;
  /** This launcher run's render jobs. */
  getRenderJobs(): Promise<RenderJobInfo[]>;
  /** Windows: the DLLs that kept this Dolphin from starting (exit 0xC0000135 / 0xC000007B). */
  findMissingDlls(dolphinType: DolphinLaunchType): Promise<MissingDll[]>;
  /** The launcher's Project+ release and the older ones for replays. */
  getPPlusVersions(): Promise<PPlusVersionsInfo>;
  /**
   * Gets an older release ready for replays: downloaded, or taken from `importFrom` (a Project+
   * folder or sd.raw of that release on this PC). Progress: PPLUS_PREPARE_PROGRESS events.
   * `reason`: noted as how its files came (default "replay").
   */
  preparePPlusRelease(release: string, importFrom?: string, reason?: PPlusPrepareReason): Promise<PPlusPrepareResult>;
  removePPlusRelease(release: string): Promise<void>;
  /** Removes Project+'s own release: its SD card and the copy Play boots (Settings > Mod Versions). */
  removeProjectPlus(): Promise<void>;
  /** Gets Project+'s files again after removeProjectPlus, as start-up gets them. */
  getProjectPlus(): Promise<void>;
  /**
   * `bootGame`: boot P+ even when the Play button is set to open Dolphin only. Not started when the
   * SD card is on another Project+ release (`wrongPPlusBuild`): replaceProjectPlusCard first.
   */
  launchNetplayDolphin(opts?: { bootGame?: boolean }): Promise<NetplayLaunchResult>;
  /**
   * Replaces an SD card of another Project+ release with the launcher's release (downloaded; the
   * old card is kept next to it). Progress on the Play button, as P+'s first download.
   */
  replaceProjectPlusCard(): Promise<void>;
  /**
   * Hands a room code to the running game; `not-running` when no netplay Dolphin is open. `ruleset`:
   * a create request's ruleset code; `visibility`: who can join its room (default: public). `replaceGame`: another
   * main game that is open and idle closes (`not-running` then), instead of `other-game` (a tournament's set).
   */
  joinRoomInGame(
    code: string,
    ruleset?: string,
    visibility?: RoomVisibility,
    replaceGame?: boolean,
  ): Promise<RoomHandOffResult>;
  /** Closes the netplay Dolphin if it is open without a game; true when none is open now. */
  closeNetplayIfIdle(): Promise<boolean>;
  /**
   * The games an Unranked / Ranked search from the game plays (docs/design/game-switch.md §4.6), by mm's ids: each
   * one's card is set up and the list written for the game; empty clears it. `looks`: each one's picture and colour
   * for a game switch's banner (§4.8), by id. Returns the games' names.
   */
  prepareSearchGames(ids: readonly string[], looks?: Readonly<Record<string, SearchGameLook>>): Promise<string[]>;
  /** A search's match in a game the running one could not switch to by itself (game-status `switchTo`), or null. */
  gameSwitchRequest(): Promise<{ gameId: string; mode: "unranked" | "ranked"; at: string } | null>;
  /** Closes the netplay game for that switch. */
  closeNetplayForSwitch(): Promise<void>;
  /** Whether the player is at the netplay game, and whether it still searches. */
  netplayFocused(): Promise<NetplayFocus>;
  /** Leaves a room request (a create with its ruleset code, if any) for the game that Play is about to start. */
  prepareRoomLaunch(code: string, ruleset?: string, visibility?: RoomVisibility): Promise<{ id: string }>;
  /** Takes a prepared room request back. */
  cancelRoomLaunch(id: string): Promise<void>;
  /** The key that opens the chat box, as an expression (common/chat_key.ts). */
  getChatKey(): Promise<string>;
  /** Sets the chat key to the pressed key; null (nothing changed) for a key that can't open chat. */
  setChatKey(press: ChatKeyPress): Promise<string | null>;
  onEvent<T extends DolphinEventType>(eventType: T, handle: (event: DolphinEventMap[T]) => void): () => void;
}

export interface DolphinInstallation {
  readonly installationFolder: string;
  get userFolder(): string;
  get sysFolder(): string;

  findDolphinExecutable(): Promise<string>;
  clearCache(): Promise<void>;
  importConfig(fromPath: string): Promise<void>;
  validate(options: {
    onStart: () => void;
    onProgress: (current: number, total: number) => void;
    onComplete: () => void;
    dolphinDownloadInfo: DolphinVersionResponse;
  }): Promise<void>;
  downloadAndInstall(options: {
    dolphinDownloadInfo: DolphinVersionResponse;
    onProgress?: (current: number, total: number) => void;
    onComplete?: () => void;
    cleanInstall?: boolean;
  }): Promise<void>;
  addGamePath(gameDir: string): Promise<void>;
  getSettings(): Promise<SyncedDolphinSettings>;
  updateSettings(options: Partial<SyncedDolphinSettings>): Promise<void>;
  getDolphinVersion(): Promise<string | undefined>;
  findPlayKey(): Promise<string>;
}
