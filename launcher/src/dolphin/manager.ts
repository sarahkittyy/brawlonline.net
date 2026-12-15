import type { ClipResolution } from "@common/clip_resolution";
import { clipResolution } from "@common/clip_resolution";
import type { InputDisplaySettings } from "@common/input_display";
import { INPUT_DISPLAY_REQUEST_FILE } from "@common/input_display";
import { onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import { pplusReleaseLabel } from "@common/pplus_releases";
import { Preconditions } from "@common/preconditions";
import { DOLPHIN_ONLINE_DIR, PPLUS_OFFLINE_LAUNCHER_DOL, PRODUCT_NAME } from "@common/product";
import { QUICK_CHAT_FILE, quickChatFileText } from "@common/quick_chat";
import { readTestMode } from "@common/test_mode";
import { readReplayHeader } from "@replays/replay_format";
import { defaultAppSettings } from "@settings/default_settings";
import type { SettingsManager } from "@settings/settings_manager";
import { Mutex } from "async-mutex";
import { spawn } from "child_process";
import { randomUUID } from "crypto";
import type { MessageBoxOptions } from "electron";
import { app, BrowserWindow, dialog } from "electron";
import electronLog from "electron-log";
import fs, { existsSync } from "fs";
import { mkdir, readdir, rename, rm, rmdir, writeFile } from "fs/promises";
import { Observable, Subject } from "observable-fns";
import os from "os";
import path from "path";
import { fileExists } from "utils/file_exists";
import { isSubdirectory } from "utils/is_subdirectory";
import { removeTree } from "utils/remove_tree";

import {
  isBrawlOnlineDolphinVersion,
  isOlderReleaseDolphin,
  notBrawlOnlineDolphinMessage,
  olderReleaseDolphinMessage,
} from "./brawl_online_build";
import { IniFile } from "./config/ini_file";
import { isAbnormalExit, keepCrashLog, keepEmissaryLog } from "./crash_log";
import { dolphinToolNextTo } from "./dolphin_tool";
import { closeEmissary, emissaryIdle } from "./emissary/close";
import type { EmissaryRecomp } from "./emissary/emissary";
import type { EmissaryLaunchInput } from "./emissary/launch";
import {
  configIniOverrides,
  NETPLAY_CODESET,
  OFFLINE_CODESET,
  prepareEmissaryLaunch,
  seedPlaybackUserData,
  setTomlValue,
  tomlString,
  unlinkBrawlSave,
  unlinkShared,
} from "./emissary/launch";
import type { EmissaryFallback, EmissaryJob } from "./emissary/types";
import { GAMES_FOLDER } from "./games/games";
import type { KeptRelease } from "./games/types";
import type { InputDelayChange } from "./input_delay_handoff";
import { clearInputDelayRequest, writeInputDelayRequest } from "./input_delay_handoff";
import { brawlSaveDir, ensureBrawlSave, isUsableBrawlSave, listBrawlSaveFiles } from "./install/brawl_save";
import {
  bundledDolphinSource,
  DOLPHIN_MANIFEST_NAME,
  installBundledDolphin,
  isOtherReleaseDolphin,
  otherReleaseDolphinMessage,
} from "./install/bundled_dolphin";
import { asDiskSpaceError, DiskSpaceError, isDiskFull } from "./install/disk_space";
import { fetchLatestVersion } from "./install/fetch_latest_version";
import { LocalDolphinInstallation } from "./install/local_installation";
import type { FolderMove } from "./install/main_folder";
import {
  chooseMainFolder,
  isOwnReplayFolder,
  MAIN_FOLDER_GAME_FILES,
  MAIN_FOLDER_REPLAYS,
  rebaseSettings,
  samePath,
} from "./install/main_folder";
import type { GameFilesTarget } from "./install/move_game_files";
import {
  checkGameFilesTarget,
  chooseGameFilesTarget,
  GameFilesMoveError,
  isInInstallFolder,
  moveEntries,
  moveGameFiles,
  removeGameFiles,
} from "./install/move_game_files";
import type { DolphinPathEnv } from "./install/paths";
import {
  defaultDolphinExecutable,
  defaultNetplayFolder,
  defaultPluginLocation,
  defaultUserTemplate,
  launcherInstallFolder,
  launchTypeFolder,
  netplayFolder,
  patchedSdCardFolder,
  PLUGIN_SD_PATH,
  projectPlusStoreFolder,
} from "./install/paths";
import { installProjectPlusBootFiles, missingProjectPlusBootFiles } from "./install/pplus_boot_files";
import { otherProjectPlusBuild } from "./install/pplus_builds";
import type { PPlusProgress, PPlusRelease, PPlusTarget } from "./install/pplus_release";
import {
  asideProjectPlusCards,
  clearProjectPlusRemoved,
  ensureNetplaySave,
  installProjectPlusFiles,
  markProjectPlusRemoved,
  missingProjectPlusFiles,
  NETPLAY_SAVE_DIR,
  netplaySaveStore,
  PPLUS_RELEASE,
  projectPlusRemoved,
  setAsideProjectPlusCard,
} from "./install/pplus_release";
import type { PPlusVersionState, PrepareProgress } from "./install/pplus_versions";
import {
  findProjectPlusCard,
  PLAYABLE_PPLUS_RELEASES,
  PPlusVersionError,
  PPlusVersions,
} from "./install/pplus_versions";
import type { PluginBinary } from "./install/sd_card";
import { assertNotProtected, installPluginOnSdCard, loadPlugin, SdCardInUseError } from "./install/sd_card";
import {
  cardOnlineFiles,
  forgetCardInPlace,
  prepareCardInPlace,
  readInPlaceState,
  recordCardInPlace,
} from "./install/sd_card_in_place";
import { DolphinInstance, MacOsRosettaRequiredError, PlaybackDolphinInstance } from "./instance";
import { deleteOversizedLogs, endLeftoverMakers } from "./leftover_makers";
import { endMaker, trackMaker } from "./maker_process";
import { activeCardCodes, extractCardCodes } from "./mods/card_codes";
import { fighterRelocFix } from "./mods/fighter_relocs";
import { findModTextures } from "./mods/mod_textures";
import type { ModsOfflineSaves, ModsRoomArg } from "./mods/mods_args";
import { buildModsDolphinArgs } from "./mods/mods_args";
import type { CardFile } from "./mods/netplay_menu";
import { netplayMenuFix } from "./mods/netplay_menu";
import { netplayStageSwitchFix } from "./mods/netplay_stages";
import { adoptOwnGame, MOD_CARD_COPY_PREFIX, planCardCopies, releaseOwnGames } from "./mods/one_card";
import type { PlusFamilyCard } from "./mods/plus_family";
import {
  cardKey,
  identifyPlusFamilyCard,
  modIdFromRelease,
  modReleaseKey,
  plainBuildName,
  plusFamilyBuild,
  plusFamilyGameSettings,
  plusFamilyPluginPath,
  replayModBuild,
  replayPlaysOn,
} from "./mods/plus_family";
import { clearModRoomFiles } from "./mods/room_files";
import { roomStageFix } from "./mods/room_stage";
import { substageFix } from "./mods/stage_substages";
import { clearTemplateSeededSaves } from "./mods/template_saves";
import type { ModBuild } from "./mods/types";
import type { RenderDolphinSettings } from "./netplay_args";
import {
  buildNetplayDolphinArgs,
  buildPlaybackDolphinArgs,
  buildRenderDolphinArgs,
  LOGGING_CONFIG_ARGS,
} from "./netplay_args";
import { findPlaybackTextures } from "./playback_textures";
import { closeIfIdle } from "./quit_if_idle";
import type { RenderDolphin, RenderKey } from "./render_queue";
import { RenderQueue } from "./render_queue";
import type { NetplayStart } from "./repeat_play";
import { repeatsStart, SharedStart } from "./repeat_play";
import { clearRoomRequest, readGameStatus } from "./room_handoff";
import { RoomWatchFiles } from "./room_watch_files";
import { keepSearchGameArt, SEARCH_GAME_ART_FOLDER } from "./search_game_art";
import { createProgressThrottle, runWithProgress } from "./setup_progress";
import type { SnapshotTarget } from "./snapshot_makers";
import {
  fileStamp,
  folderStamp,
  orderSnapshotTargets,
  saveStamp,
  settingsStamp,
  SNAPSHOT_MAKER_TIMEOUT_MS,
  snapshotKeyFile,
  SnapshotMakers,
} from "./snapshot_makers";
import type {
  DolphinEvent,
  DolphinSetupPhase,
  NetplayLaunchResult,
  PlaybackMark,
  PlaybackOverlayFile,
  PlusFamilyLaunchResult,
  ReplayCommunication,
  ReplayPlaybackStatus,
  ReplayPlayChoice,
  ReplayPlayResult,
  SearchGameLook,
  SpectatorChatFile,
  SpectatorListFile,
} from "./types";
import { DolphinErrorType, DolphinEventType, DolphinLaunchType, ROOM_WATCH_INSTANCE_ID } from "./types";

/** Progress events are sent at most this often per launch type (a 2 GB step has thousands of chunks). */
const PROGRESS_INTERVAL_MS = 100;
/** How often the open netplay game's room watch clips file is looked at (room_watch_files.ts). */
const ROOM_WATCH_POLL_MS = 1000;

const PPLUS_PHASES: Record<PPlusProgress["phase"], DolphinSetupPhase> = {
  download: "downloadProjectPlus",
  verify: "verifyProjectPlus",
  extract: "extractProjectPlus",
  update: "updateProjectPlus",
};

const log = electronLog.scope("dolphin/manager");

// DolphinManager should be in control of all dolphin instances that get opened for actual use.
// This includes playing netplay, viewing replays and configuring Dolphin.
//
// Differences from Slippi: one Dolphin build (ours) serves both netplay and playback; it ships
// inside the launcher package and is installed into userData/netplay from there (so it updates
// with the launcher) instead of being downloaded; P+'s own files (SD card, launcher DOLs, Brawl
// save template) are downloaded from P+'s official release at setup, with Slippi's Dolphin
// download progress; and Play boots P+'s netplay launcher DOL with the Brawl disc as Dolphin's
// default ISO, the way P+ does.
export class DolphinManager {
  private playbackDolphinInstances = new Map<string, PlaybackDolphinInstance>();
  /** The Project+ release each playback Dolphin's card is on (null: the launcher's own). */
  private playbackReleases = new Map<string, string | null>();
  /**
   * What each playback instance was started to play with: EmissaryRecomp when Play plays with it
   * (replays, highlights, spectating; never a render or Configure), else the playback Dolphin. An
   * instance that fell back to Dolphin still says EmissaryRecomp, so it isn't started again for each request.
   */
  private playbackEngines = new Map<string, "dolphin" | "emissary">();
  /** A render Dolphin's music and video height (set on its command line). */
  private renderSettings = new Map<string, string>();
  /** The seek bar's launcher side (`<comm>.overlay.json`): the renderer's (use_playback_overlay.ts), for every playback Dolphin. */
  private playbackOverlay: PlaybackOverlayFile | null = null;
  /**
   * A replay's stars on the seek bar (its highlights, hotkey clips and manual clips: replays/replay_marks.ts), given
   * to every replay played (`normal` / `queue`) once they are known; none without it.
   */
  replayMarks: ((paths: string[]) => Promise<PlaybackMark[]>) | null = null;
  /** Configured Brawl Mods builds (mods/setup.ts), for finding a mod's card when playing its replays. */
  modBuilds: (() => ModBuild[]) | null = null;
  /** Older releases of catalog games kept for replays (games/setup.ts): a replay of one plays on it. */
  gameReleases: (() => Promise<KeptRelease[]>) | null = null;
  /**
   * The launcher's look (game_assets/setup.ts): `keep` copies what of it comes from Project+'s card before the card is
   * removed (removeProjectPlus), `refresh` extracts it again after.
   */
  projectPlusLook: { keep: (card: string) => Promise<void>; refresh: () => Promise<unknown> } | null = null;
  private pplusVersionStore: PPlusVersions | null = null;
  /** Cards put aside whose files were already taken for their release this run (pplusVersionStates). */
  private readonly asideCardsRead = new Set<string>();
  private netplayDolphinInstance: DolphinInstance | null = null;
  private emissary: (() => EmissaryRecomp) | null = null;
  /** A Brawlback match is on, in Brawlback's own Dolphin (brawlback/setup.ts). */
  private brawlbackMatch: () => boolean = () => false;
  /** The netplay game the launcher is closing for a Brawlback match: however it exits, it did not crash. */
  private netplayClosedOnPurpose: DolphinInstance | null = null;
  /** The open netplay instance is EmissaryRecomp (not Dolphin): it is always in its game. */
  private netplayIsEmissary = false;
  /** When Play started the open netplay Dolphin, and whether it boots P+ (null: Configure's, or none). */
  private netplayStart: NetplayStart | null = null;
  /**
   * The game the open netplay Dolphin plays when it is not Project+: a Brawl Mods build's name, or
   * "Project Punch". Null for Play's P+, Configure's, or none. That game has no P+ online plugin,
   * so a room click is not handed to it (bug report #281).
   */
  private netplayOtherGame: string | null = null;
  /** The mod of Project+ the netplay instance plays in P+'s online flow (launchPlusFamilyDolphin, in Dolphin
   * or EmissaryRecomp): mm's id; null for P+ itself or another game. It takes P+'s hand-offs. */
  private netplayPlusFamily: string | null = null;
  /** The catalog game id (`ModBuild.catalogId`) the open netplay instance plays online, if any. */
  private netplayCatalogId: string | null = null;
  /** The Play start that is running, per boot choice: Play pressed again waits for it (repeat_play.ts). */
  private netplayStarts = new SharedStart<boolean, NetplayLaunchResult>();
  /** A mod of Project+ started for online play (launchPlusFamilyDolphin), by the game's id. */
  private plusFamilyStarts = new SharedStart<string, PlusFamilyLaunchResult>();
  private versionCache = new Map<string, string>();
  /** The `--version` runs the set-up started, per executable, while they run (versionCache after). */
  private versionProbes = new Map<string, Promise<string | undefined>>();
  private bundledInstall: Promise<void> | null = null;
  /** Whether bundledInstall finished: one that did is redone when the executable has gone since. */
  private bundledInstallDone = false;
  /** Whether the bundled Dolphin of another release (_otherReleaseBundledDolphin) was logged. */
  private otherReleaseLogged = false;
  private projectPlusInstall: Promise<void> | null = null;
  /** Switched to a mod: the share of P+'s files a mod needs, while it comes down (_ensureModBootFiles). */
  private modBootInstall: Promise<void> | null = null;
  /** True while Settings moves the game files (moveGameFiles): nothing may start Dolphin. */
  private movingGameFiles = false;
  /** Points the replay database's rows at moved folders (setReplayPathRebaser). */
  private replayPathRebaser: ((move: FolderMove) => Promise<void>) | null = null;
  /** Start-up's move of game files out of the launcher's install folder, while it runs. */
  private installFolderRescue: Promise<boolean> | null = null;
  private eventSubject = new Subject<DolphinEvent>();
  private shouldSendProgress = createProgressThrottle(PROGRESS_INTERVAL_MS);
  /** Runs before a new Dolphin starts and throws to stop it (the launcher's update check). */
  // Any launch stops a snapshot maker first (snapshot_makers.ts).
  private launchGate: () => Promise<void> = async () => {
    await this.snapshotMakers?.stop();
  };
  /**
   * Play and the playback Dolphin start one at a time: both may write the plugin into P+'s card
   * (install/sd_card_in_place.ts). Bug report #19 (2026-10-15): Spectate clicked again during the
   * first start's 2 GB copy (before one card per game) started a second copy, which deleted the first
   * one's `.partial`; both failed, every time.
   */
  private sdCardStarts = new Mutex();
  events = Observable.from(this.eventSubject);

  constructor(private settingsManager: SettingsManager) {}

  /** Room watch's clips in the open netplay game (followRoomWatchClips). */
  private roomWatchFiles: RoomWatchFiles | null = null;

  /**
   * Room watch's clips in the open netplay game (room_watch_files.ts): its clips file as playback statuses of
   * ROOM_WATCH_INSTANCE_ID (manual_clips.ts, use_playback_overlay.ts), and the seek bar's launcher side
   * (setPlaybackOverlay's) written for it. Once, at the start.
   */
  followRoomWatchClips(): void {
    if (this.roomWatchFiles) {
      return;
    }
    const files = new RoomWatchFiles({
      onlineDir: () => {
        if (!this.netplayDolphinInstance) {
          return null;
        }
        try {
          return this.netplayOnlineDir();
        } catch {
          return null;
        }
      },
      overlay: () => this.playbackOverlay,
      onStatus: (status) =>
        this.eventSubject.next({ type: DolphinEventType.PLAYBACK_STATUS, instanceId: ROOM_WATCH_INSTANCE_ID, status }),
    });
    this.roomWatchFiles = files;
    const timer = setInterval(
      () => void files.tick().catch((err) => log.warn(`room watch clips: ${err}`)),
      ROOM_WATCH_POLL_MS,
    );
    timer.unref?.();
  }

  private renderQueue: RenderQueue | null = null;

  /** The rendered videos' height (Settings > Clips). */
  clipResolution(): ClipResolution {
    return clipResolution(this.settingsManager.get().settings.clipResolution);
  }

  /** Highlights rendered to video (render_queue.ts), into the Clips folder (Settings > Clips). */
  get renders(): RenderQueue {
    if (!this.renderQueue) {
      this.renderQueue = new RenderQueue({
        launch: async (key) => this.launchRenderDolphin(key),
        folder: () => this.settingsManager.getClipsFolder(),
        emit: (job) => this.eventSubject.next({ type: DolphinEventType.RENDER_PROGRESS, job }),
      });
    }
    return this.renderQueue;
  }

  /** No new Dolphin (Play, replays, Configure) starts while `gate` throws. A running one is left alone. */
  setLaunchGate(gate: () => Promise<void>): void {
    this.launchGate = async () => {
      await this.snapshotMakers?.stop();
      await gate();
    };
  }

  /**
   * Brawlback crossplay (brawlback/setup.ts): while `inMatch`, Brawlback's own Dolphin plays a
   * match. It has the controller adapter, so no game of ours starts beside it, and the launcher
   * counts as busy.
   */
  setBrawlbackMatch(inMatch: () => boolean): void {
    this.brawlbackMatch = inMatch;
  }

  /** Play, a room, Other Games or Project Punch while a Brawlback match is on: its Dolphin is the open game. */
  private _assertNoBrawlbackMatch(): void {
    if (this.brawlbackMatch()) {
      throw new Error("Dolphin is already open with a game. Close it first.");
    }
  }

  /**
   * Brawlback's matchmaking found a match first (brawlback/brawlback.ts): the open netplay game
   * closes whatever it is doing, a search in the waiting room included. The match is played in
   * Brawlback's Dolphin, and one game at a time has the controller adapter. The game is asked
   * first, so it cancels its search and writes its saves as when its window is closed; one that
   * has not closed by then (`closingTimeoutMs`, 1.5 s unless given) is ended. Resolves once it is
   * gone.
   */
  async closeNetplayForBrawlback(closingTimeoutMs = 1500): Promise<void> {
    await this._closeNetplayOnPurpose("A Brawlback match was found", closingTimeoutMs);
  }

  /**
   * A search of several games found its match in a game this Dolphin could not switch to by itself (no snapshot of
   * it yet, docs/design/game-switch.md §4.3): the game closes as for a Brawlback match, and the launcher starts that
   * game with the paired Play.
   */
  async closeNetplayForSwitch(): Promise<void> {
    await this._closeNetplayOnPurpose("A search's match is in another game", 1500);
  }

  private async _closeNetplayOnPurpose(why: string, closingTimeoutMs: number): Promise<void> {
    const instance = this.netplayDolphinInstance;
    if (!instance) {
      return;
    }
    this.netplayClosedOnPurpose = instance;
    if (this.netplayIsEmissary) {
      log.info(`${why}: closing EmissaryRecomp`);
      await this._closeEmissary(instance);
    } else {
      log.info(`${why}: closing the netplay Dolphin`);
      const dir = this.netplayOnlineDir();
      await mkdir(dir, { recursive: true });
      // The other player is waiting, and the player is looking at a desktop meanwhile. A game that
      // has answered has stopped its game within a tenth of a second (its search cancelled, its
      // save and card closed); what it does after that until it exits took 2 to 4 seconds when
      // measured. It gets a second and a half of it, not the fifteen a quitting launcher gives
      // (longer when the controller needs it to close by itself: brawlback/controls.ts
      // padNeedsOurGameToLetGo).
      const closed = await closeIfIdle(dir, () => this.netplayDolphinInstance === instance, {
        force: true,
        closingTimeoutMs,
        pollMs: 50,
        log: (message) => log.info(message),
      });
      if (!closed) {
        log.warn("The netplay Dolphin did not close: ending it");
        instance.stop();
      }
    }
    // The process is gone once its close event cleared the instance.
    for (let waited = 0; this.netplayDolphinInstance === instance && waited < 5000; waited += 50) {
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  /** EmissaryRecomp (emissary/setup.ts): Play starts it instead of Dolphin when Settings > Game says so. */
  setEmissary(emissary: () => EmissaryRecomp): void {
    this.emissary = emissary;
  }

  /** True while the netplay Dolphin the launcher started (Play, or Configure) is running. */
  isNetplayRunning(): boolean {
    return this.netplayDolphinInstance != null;
  }

  /**
   * What the open netplay Dolphin plays instead of Project+ (a Brawl Mods build's name, or
   * "Project Punch"), or null (P+, Configure's, or none open). P+'s rooms, Direct and queues can't
   * be handed to that game: it has no P+ online plugin, so it would hold the request without ever
   * going there (bug report #281).
   */
  runningOtherGame(): string | null {
    return this.netplayDolphinInstance != null ? this.netplayOtherGame : null;
  }

  /** The mod of Project+ the open netplay instance plays in P+'s online flow (mm's id), or null (Project+, none). */
  runningPlusFamily(): string | null {
    return this.netplayDolphinInstance != null ? this.netplayPlusFamily : null;
  }

  /**
   * The game that keeps a room, Direct or queue from being handed to the open netplay instance, by its name, or
   * null: a game without P+'s online plugin (runningOtherGame), or a game of P+'s online flow other than the one
   * the client is switched to (Settings `onlineGame`, the logo's menu: a Cobalt game would search Cobalt's
   * queue for a click made in Project+'s client).
   */
  handOffRefusedBy(): string | null {
    if (this.netplayDolphinInstance == null) {
      return null;
    }
    const want = onlineGame(this.settingsManager.get().settings.onlineGame);
    if (this.netplayPlusFamily != null) {
      return this.netplayPlusFamily === want.id ? null : onlineGame(this.netplayPlusFamily).name;
    }
    if (this.netplayOtherGame != null) {
      return this.netplayOtherGame;
    }
    return want.id === PPLUS_ONLINE_GAME ? null : onlineGame(PPLUS_ONLINE_GAME).name;
  }

  /** The catalog game id the open netplay instance plays in P+'s online flow, or null. */
  runningCatalogId(): string | null {
    return this.netplayDolphinInstance != null ? this.netplayCatalogId : null;
  }

  /**
   * True while quitting the launcher would cut something off: a Dolphin it started is open (a game,
   * a replay, Configure, a render), a render waits for its turn, or Dolphin, Project+ or the game
   * files are being installed or moved. A downloaded launcher update waits for this to clear before
   * it installs itself (AppUpdater.installWhenIdle).
   */
  isBusy(): boolean {
    const rendering = this.renderQueue?.jobs().some((job) => !["done", "error", "cancelled"].includes(job.state));
    return (
      this.netplayDolphinInstance != null ||
      this.brawlbackMatch() ||
      this.playbackDolphinInstances.size > 0 ||
      (this.bundledInstall != null && !this.bundledInstallDone) ||
      this.projectPlusInstall != null ||
      this.modBootInstall != null ||
      this.movingGameFiles ||
      this.installFolderRescue != null ||
      rendering === true
    );
  }

  /**
   * Closes the open netplay Dolphin if it has no game (its main window only, after the game was
   * stopped, or Configure), so Play, a room or Other Games can start one without the player closing
   * it first (quit_if_idle.ts). True when no netplay Dolphin is open (any more); false while one is
   * in a game. A playback Dolphin (a replay, a spectated game) is never asked: it has its own User
   * folder and is not the game.
   */
  async closeNetplayIfIdle(): Promise<boolean> {
    if (!this.netplayDolphinInstance) {
      return true;
    }
    // EmissaryRecomp has no window without its game: it is never "open without a game", and
    // Project+ clicks are handed to it (closeNetplayForOtherGame closes it for another game).
    if (this.netplayIsEmissary) {
      return false;
    }
    const dir = this.netplayOnlineDir();
    await mkdir(dir, { recursive: true });
    return await closeIfIdle(dir, () => this.netplayDolphinInstance != null, { log: (message) => log.info(message) });
  }

  /**
   * The launcher is quitting: in its Launch Project+ mode (`launchGameOnPlay`) the open netplay
   * Dolphin closes with it, game or not (2026-10-24). It is asked first, so it leaves its room and
   * writes its saves as when its window is closed; one that has not closed by then is ended. In the
   * Launch Dolphin mode, and for a playback Dolphin (a replay, a spectated game), nothing changes.
   */
  async closeNetplayForQuit(): Promise<void> {
    const instance = this.netplayDolphinInstance;
    if (!instance || !this.settingsManager.get().settings.launchGameOnPlay) {
      return;
    }
    if (this.netplayIsEmissary) {
      log.info("The launcher is quitting: closing EmissaryRecomp");
      await this._closeEmissary(instance);
      return;
    }
    log.info("The launcher is quitting: closing the netplay Dolphin");
    const dir = this.netplayOnlineDir();
    await mkdir(dir, { recursive: true });
    const closed = await closeIfIdle(dir, () => this.netplayDolphinInstance === instance, {
      force: true,
      log: (message) => log.info(message),
    });
    if (!closed) {
      log.warn("The netplay Dolphin did not close: ending it");
      instance.stop();
    }
  }

  /** True while EmissaryRecomp is the open netplay game. */
  isEmissaryRunning(): boolean {
    return this.netplayDolphinInstance != null && this.netplayIsEmissary;
  }

  /**
   * Why another game can't start while the netplay game stays open: it names EmissaryRecomp when
   * that is what is open (Sarah's board: Play pressed with the recomp open said "Dolphin is already
   * open"). The recomp has no window without its game, so it is just "open".
   */
  netplayOpenMessage(): string {
    return this.isEmissaryRunning()
      ? "Emissary is already open. Close it first."
      : "Dolphin is already open with a game. Close it first.";
  }

  /**
   * Another game (an Other Games room, Project Punch, Dolphin's controller settings for them) is
   * about to start (in Dolphin; Project Punch maybe in EmissaryRecomp again). An open Dolphin closes if it has no game (closeNetplayIfIdle);
   * EmissaryRecomp closes unless its game is busy (a match, a search, a set between its games:
   * emissary/close.ts). True when nothing is open any more.
   */
  async closeNetplayForOtherGame(): Promise<boolean> {
    const instance = this.netplayDolphinInstance;
    if (!instance) {
      return true;
    }
    if (!this.netplayIsEmissary) {
      return await this.closeNetplayIfIdle();
    }
    const idle = await emissaryIdle(this.netplayOnlineDir(), instance.pid);
    if (!idle.idle) {
      log.info(`EmissaryRecomp stays open for another game: ${idle.why}`);
      return false;
    }
    log.info("Closing EmissaryRecomp: another game starts");
    return await this._closeEmissary(instance);
  }

  /**
   * A newer EmissaryRecomp was downloaded while it ran (staged): a room, Direct or queue click
   * closes it when its game is idle, so the click starts the new version (the update applies
   * before the next game, never during one, and never between a set's games). True when it closed.
   * Project Punch in it stays, as in Dolphin: the click is refused (handOffRefusedBy).
   */
  async closeEmissaryForUpdate(): Promise<boolean> {
    const instance = this.netplayDolphinInstance;
    const emissary = this.emissary?.();
    // (A game without P+'s online plugin: Project Punch. A mod of P+ has one: netplayPlusFamily.)
    const noPlugin = this.netplayOtherGame != null && this.netplayPlusFamily == null;
    if (!instance || !this.netplayIsEmissary || !emissary || noPlugin) {
      return false;
    }
    const staged = await emissary.stagedVersion();
    if (!staged) {
      return false;
    }
    const idle = await emissaryIdle(this.netplayOnlineDir(), instance.pid);
    if (!idle.idle) {
      log.info(`EmissaryRecomp ${staged} is downloaded; the open one stays: ${idle.why}`);
      return false;
    }
    log.info(`Closing EmissaryRecomp: ${staged} is downloaded and its game is idle`);
    return await this._closeEmissary(instance);
  }

  private async _closeEmissary(instance: DolphinInstance): Promise<boolean> {
    return await closeEmissary(
      instance.pid,
      () => this.netplayDolphinInstance === instance,
      () => instance.stop(),
      { log: (message) => log.info(message) },
    );
  }

  /** The input delay and offline frames as a game takes them (`interpolates`: EmissaryRecomp interpolating). */
  private _inputDelayForGame(interpolates: boolean): { inputDelay: number; offlineInputDelay: number } {
    return {
      inputDelay: this.settingsManager.getGameInputDelay(interpolates),
      offlineInputDelay: this.settingsManager.getOfflineDelayFrames(interpolates),
    };
  }

  /**
   * The input delay and offline frames for the netplay game open now, or the next Dolphin when none is
   * (common/input_delay.ts `inputDelayForGame`: Match Offline plays a frame less in an EmissaryRecomp that
   * interpolates).
   */
  async inputDelayForRunningGame(): Promise<{ inputDelay: number; offlineInputDelay: number }> {
    const emissary = this.netplayDolphinInstance && this.netplayIsEmissary ? this.emissary?.() : undefined;
    return this._inputDelayForGame(emissary ? await emissary.interpolates() : false);
  }

  /**
   * The Input Delay setting or the offline delay changed: a running netplay Dolphin (Play, a room,
   * Other Games, Project Punch) takes it from the next frame of its game (input_delay_handoff.ts).
   * Its Dolphin.ini has it already.
   */
  async sendInputDelayToGame(change: InputDelayChange): Promise<void> {
    if (!this.netplayDolphinInstance) {
      return;
    }
    const dir = this.netplayOnlineDir();
    await mkdir(dir, { recursive: true });
    const req = await writeInputDelayRequest(dir, change);
    log.info(
      `Input delay ${change.inputDelay ?? "unchanged"}, offline ${
        change.offlineDelay ?? "unchanged"
      } sent to the running game (request ${req.id})`,
    );
  }

  /**
   * The Input Display setting changed (common/input_display.ts): a running game (Play, a room, a
   * replay or a spectated game) moves its box at once. Each one's Dolphin.ini has it already.
   */
  async sendInputDisplayToGame(inputDisplay: InputDisplaySettings): Promise<void> {
    const dirs: string[] = [];
    if (this.netplayDolphinInstance) {
      dirs.push(this.netplayOnlineDir());
    }
    if (this.playbackDolphinInstances.size > 0) {
      dirs.push(path.join(this.getInstallation(DolphinLaunchType.PLAYBACK).userFolder, DOLPHIN_ONLINE_DIR));
    }
    await Promise.all(
      dirs.map(async (dir) => {
        await mkdir(dir, { recursive: true });
        const file = path.join(dir, INPUT_DISPLAY_REQUEST_FILE);
        const tmp = `${file}.${randomUUID()}.tmp`;
        await writeFile(tmp, JSON.stringify({ version: 1, ...inputDisplay }));
        await rename(tmp, file);
      }),
    );
  }

  /**
   * Quick chat's messages (common/quick_chat.ts) for the game: quick-chat.json in the netplay online
   * folder, which Play's game and EmissaryRecomp read, and re-read when it changes while they run.
   */
  async writeQuickChat(): Promise<void> {
    const dir = this.netplayOnlineDir();
    await mkdir(dir, { recursive: true });
    const file = path.join(dir, QUICK_CHAT_FILE);
    const tmp = `${file}.${randomUUID()}.tmp`;
    await writeFile(tmp, quickChatFileText(this.settingsManager.getQuickChat()));
    await rename(tmp, file);
  }

  /**
   * The Disable Chat setting changed: chat-settings.json in the netplay online folder, which a
   * running game (Dolphin or EmissaryRecomp) takes within a second (Online::Chat::PollLauncherFile)
   * and deletes. Its Dolphin.ini has it already. Written when nothing runs too: the next game reads
   * the same value from Dolphin.ini anyway.
   */
  /** Settings > Appearance > Show Ranking for a running game (core: Online/Ranked.h PollLauncherFile). */
  async sendRankDisplayToGame(shown: boolean): Promise<void> {
    if (!this.netplayDolphinInstance) {
      return;
    }
    const dir = this.netplayOnlineDir();
    await mkdir(dir, { recursive: true });
    const file = path.join(dir, "rank-display.json");
    const tmp = `${file}.${randomUUID()}.tmp`;
    await writeFile(tmp, JSON.stringify({ version: 1, shown }));
    await rename(tmp, file);
  }

  /** Manual Clip Hotkey changed while the game runs: its "Clip Saved" goes by it from the next game. */
  async sendClipHotkeyToGame(buttons: number): Promise<void> {
    if (!this.netplayDolphinInstance) {
      return;
    }
    const dir = this.netplayOnlineDir();
    await mkdir(dir, { recursive: true });
    const file = path.join(dir, "clip-hotkey.json");
    const tmp = `${file}.${randomUUID()}.tmp`;
    await writeFile(tmp, JSON.stringify({ version: 1, buttons }));
    await rename(tmp, file);
  }

  async sendChatSettingsToGame(disableChat: boolean): Promise<void> {
    const dir = this.netplayOnlineDir();
    await mkdir(dir, { recursive: true });
    const file = path.join(dir, "chat-settings.json");
    const tmp = `${file}.${randomUUID()}.tmp`;
    await writeFile(tmp, JSON.stringify({ version: 1, disabled: disableChat }));
    await rename(tmp, file);
  }

  /** The netplay User folder (its `Config` has the controller settings). */
  netplayUserFolder(): string {
    return this.getInstallation(DolphinLaunchType.NETPLAY).userFolder;
  }

  /** The netplay User folder's online folder (`user.json`, the room hand-off files). */
  netplayOnlineDir(): string {
    return path.join(this.getInstallation(DolphinLaunchType.NETPLAY).userFolder, DOLPHIN_ONLINE_DIR);
  }

  /** The netplay folder: the bundled Dolphin, its User folder, P+'s files (paths.ts). */
  netplayFolder(): string {
    return netplayFolder(app.getPath("userData"), this.settingsManager.get().settings.gameFilesFolder);
  }

  private _pathEnv(): DolphinPathEnv {
    return {
      env: process.env,
      isDevelopment: !app.isPackaged,
      devRepoRoot: process.cwd(),
      netplayFolder: this.netplayFolder(),
    };
  }

  /** The configured executable, or the default for this machine. */
  getDolphinExecutablePath(launchType: DolphinLaunchType): string {
    return this.settingsManager.getDolphinPath(launchType) ?? defaultDolphinExecutable(launchType, this._pathEnv());
  }

  /**
   * DolphinTool: the bundled Dolphin's, also when Settings name another Dolphin. Another build's
   * folder may have none (bug report #158: a mod's own Dolphin, so adding a game failed with
   * "spawn ...DolphinTool.exe ENOENT"), or one without our commands (gamedata, sdhash).
   */
  dolphinToolPath(): string {
    return dolphinToolNextTo(defaultDolphinExecutable(DolphinLaunchType.NETPLAY, this._pathEnv()));
  }

  getInstallation(launchType: DolphinLaunchType): LocalDolphinInstallation {
    const exePath = this.getDolphinExecutablePath(launchType);
    const portable = existsSync(path.join(path.dirname(exePath), "portable.txt"));
    // Only the netplay User folder is seeded with P+'s files (2 GB SD card). Playback has
    // nothing to play until our replay format exists, so it gets a plain User folder.
    const template = launchType === DolphinLaunchType.NETPLAY ? defaultUserTemplate(this._pathEnv()) : null;
    const dataFolder =
      launchType === DolphinLaunchType.NETPLAY
        ? this.netplayFolder()
        : path.join(app.getPath("userData"), launchTypeFolder(launchType));
    return new LocalDolphinInstallation(launchType, exePath, dataFolder, template, portable);
  }

  /**
   * Slippi downloads or updates its Dolphin here. We check the configured build
   * and prepare its User folder; the update channel hook is a stub for now.
   */
  async installDolphin(dolphinType: DolphinLaunchType): Promise<void> {
    const useBeta = false;
    const update = await fetchLatestVersion(dolphinType, useBeta).catch((err) => {
      log.warn(`Could not check for Dolphin updates: ${err}`);
      return null;
    });
    if (update) {
      log.info(`Dolphin ${update.version} is available, but installing updates is not implemented yet`);
    }

    if (this._gameFilesInInstallFolder() && (await this._moveGameFilesOutOfInstallFolder())) {
      // The move installs both Dolphins again in the new folder.
      return;
    }

    const dolphinInstall = this.getInstallation(dolphinType);
    try {
      await this._installBundledDolphin();
      if (dolphinType === DolphinLaunchType.NETPLAY) {
        await this.ensureNetplayUserFolder();
        // Switched to a mod (the logo's menu): only what a mod needs of P+'s files; P+'s card when it is switched back
        // (the page asks for this set-up again then), or when something of Project+'s own needs it. The same after the
        // player removed Project+ (Settings > Mod Versions): it comes back when something plays it (Play, a replay).
        await (this._switchedToMod() || (await this.projectPlusRemoved())
          ? this._ensureModBootFiles(dolphinInstall)
          : this._ensureProjectPlusFiles(dolphinInstall));
      }
      await dolphinInstall.validate({
        onStart: () => this._onStart(dolphinType),
        onProgress: (current, total) => this._onProgress(dolphinType, current, total),
        onComplete: () => undefined,
        dolphinDownloadInfo: { version: "", downloadUrls: { darwin: "", linux: "", win32: "" } },
      });
    } catch (err) {
      log.error(err);
      // Still mark it as ready so Play shows the real error (missing executable) when pressed.
      this._onComplete(dolphinType, undefined);
      throw await asDiskSpaceError(err, this.netplayFolder(), "Dolphin's set-up");
    }

    const isoPath = this.settingsManager.get().settings.isoPath;
    if (isoPath) {
      const gameDir = path.dirname(isoPath);
      await dolphinInstall.addGamePath(gameDir);
      if (dolphinType === DolphinLaunchType.NETPLAY) {
        await dolphinInstall.setDefaultIso(isoPath);
      }
    }

    // Ready as soon as the build is found. `--version` can take many seconds (our build
    // initialises Qt first), so report the version when it arrives, cached per executable.
    const exePath = this.getDolphinExecutablePath(dolphinType);
    this._onComplete(dolphinType, this._cachedVersion(dolphinType));
    if (!this.versionCache.has(exePath)) {
      // The netplay and playback set-ups share the executable, and its one `--version` run.
      let probe = this.versionProbes.get(exePath);
      if (!probe) {
        probe = dolphinInstall.getDolphinVersion().then((version) => {
          this.versionProbes.delete(exePath);
          if (version) {
            this.versionCache.set(exePath, version);
          }
          return version;
        });
        this.versionProbes.set(exePath, probe);
      }
      void probe.then(async (version) => {
        this._onComplete(dolphinType, version);
        if (dolphinType === DolphinLaunchType.NETPLAY) {
          await this._otherReleaseBundledDolphin(version);
        }
      });
    }
  }

  /**
   * Plays replays (docs/design/replays.md §6.2) in the playback Dolphin: the same executable as
   * Play, with its own User folder (its own graphics settings and window, and a Brawl save of its
   * own), booting the game from the netplay install's P+ files and patched SD card. A replay's
   * game settings come from the replay itself (Dolphin forces them for the run only).
   */
  /** Whether the playback Dolphin `id` is open. */
  isPlaybackOpen(id = "playback"): boolean {
    return this.playbackDolphinInstances.has(id);
  }

  /** What the playback Dolphin `id` plays (its status file), or null when it isn't open. */
  async playbackStatus(id = "playback"): Promise<ReplayPlaybackStatus | null> {
    return (await this.playbackDolphinInstances.get(id)?.readStatus()) ?? null;
  }

  /** Writes the spectator chat for the playback Dolphin `id`'s window; false when it isn't open. */
  async writePlaybackChat(id: string, chat: SpectatorChatFile | null): Promise<boolean> {
    const instance = this.playbackDolphinInstances.get(id);
    if (!instance) {
      return false;
    }
    await instance.writeChat(chat);
    return true;
  }

  /** Writes the spectator list (the chat's Spectators window) for the playback Dolphin `id`; false when it isn't open. */
  async writePlaybackSpectators(id: string, list: SpectatorListFile | null): Promise<boolean> {
    const instance = this.playbackDolphinInstances.get(id);
    if (!instance) {
      return false;
    }
    await instance.writeSpectators(list);
    return true;
  }

  /** The seek bar's launcher side for the playback Dolphins (also each one started later). */
  async setPlaybackOverlay(overlay: PlaybackOverlayFile | null): Promise<void> {
    this.playbackOverlay = overlay;
    await Promise.all(
      [...this.playbackDolphinInstances.entries()]
        .filter(([id]) => id !== "render" && id !== "configure")
        .map(([, instance]) => instance.writeOverlay(overlay).catch((err) => log.warn(`overlay: ${err}`))),
    );
  }

  /** A replay request's stars, once they are known: written to it again (the same commandId). */
  private async addReplayMarks(instance: PlaybackDolphinInstance, comm: ReplayCommunication): Promise<void> {
    const paths = comm.mode === "normal" && comm.replay ? [comm.replay] : (comm.queue ?? []).map((q) => q.path);
    if (!this.replayMarks || !comm.commandId || !paths.length) {
      return;
    }
    try {
      const marks = await this.replayMarks(paths);
      if (marks.length && !(await instance.update(comm.commandId, { marks }))) {
        log.info("replay marks: another request plays now");
      }
    } catch (err) {
      log.warn(`replay marks: ${err instanceof Error ? err.message : err}`);
    }
  }

  /** Closes the playback Dolphin `id`. */
  closePlaybackDolphin(id = "playback"): void {
    this.playbackDolphinInstances.get(id)?.stop();
  }

  /** Where spectated games are written (docs/design/spectating.md §3.3): the playback User folder's `Spectate`. */
  spectateDir(): string {
    return path.join(this.getInstallation(DolphinLaunchType.PLAYBACK).userFolder, "Spectate");
  }

  /**
   * Plays `replayComm` in the playback Dolphin `id`. `pplusRelease`: the Project+ release the
   * replays were recorded on, when it is not the launcher's own: the Dolphin then boots that
   * release's card (pplus_versions.ts; its files must be here: preparePPlusRelease), and a running
   * one on another release is closed first.
   */
  async launchPlaybackDolphin(
    id: string,
    replayComm: ReplayCommunication,
    { pplusRelease = null, render }: { pplusRelease?: string | null; render?: RenderDolphinSettings } = {},
  ): Promise<void> {
    const release = pplusRelease && pplusRelease !== this.pplusVersions().currentRelease ? pplusRelease : null;
    // A second request waits, then finds the Dolphin the first one opened.
    await this.sdCardStarts.runExclusive(() => this._launchPlaybackDolphin(id, replayComm, release, render));
  }

  /**
   * The render Dolphin (render_queue.ts): the playback Dolphin with no window (`-b --render`),
   * started by the first request, in its own User folder (`<userData>/render/User`) so that it never
   * shares a NAND or a log with a playback Dolphin open at the same time.
   */
  launchRenderDolphin({ release, music, resolution }: RenderKey): RenderDolphin {
    const id = "render";
    return {
      play: (comm) => this.launchPlaybackDolphin(id, comm, { pplusRelease: release, render: { music, resolution } }),
      readStatus: async () => (await this.playbackDolphinInstances.get(id)?.readStatus()) ?? null,
      isOpen: () => this.playbackDolphinInstances.has(id),
      close: async () => {
        const instance = this.playbackDolphinInstances.get(id);
        if (instance) {
          await this._stopPlayback(id, instance);
        }
      },
    };
  }

  private _renderInstallation(): LocalDolphinInstallation {
    return new LocalDolphinInstallation(
      DolphinLaunchType.PLAYBACK,
      this.getDolphinExecutablePath(DolphinLaunchType.PLAYBACK),
      path.join(app.getPath("userData"), "render"),
    );
  }

  /** The render Dolphin's User folder (its logs go in a bug report's zip). */
  renderUserFolder(): string {
    return this._renderInstallation().userFolder;
  }

  private async _launchPlaybackDolphin(
    id: string,
    replayComm: ReplayCommunication,
    release: string | null,
    render?: RenderDolphinSettings,
  ): Promise<void> {
    const playbackInstallation = render ? this._renderInstallation() : this.getInstallation(DolphinLaunchType.PLAYBACK);
    this._assertNotMoving();
    const netplayInstallation = this.getInstallation(DolphinLaunchType.NETPLAY);
    await this._repairBundledDolphin();
    const dolphinPath = await playbackInstallation.findDolphinExecutable();
    if (!render) {
      await this._assertBrawlOnlineDolphin(DolphinLaunchType.PLAYBACK);
    }
    await playbackInstallation.ensureUserFolder();

    const configuring = this.playbackDolphinInstances.get("configure");
    if (configuring) {
      throw new Error("Cannot open dolphin if a configuring dolphin is open.");
    }
    const modId = modIdFromRelease(release);
    const modCard = modId ? await this._findPlusFamilyCard(modId) : null;
    if (modId && !modCard) {
      const name = plusFamilyBuild(modId)?.name ?? modId;
      throw new Error(`Could not find ${name}'s SD card. Add ${name} in Games, then try again.`);
    }
    // "Play Project+ with: EmissaryRecomp": replays, highlights and spectated games in it too (a
    // spectated game opened Dolphin with EmissaryRecomp set). A render (the recomp can't make
    // videos) and Configure stay Dolphin's.
    const engine =
      !render && id !== "configure" && this.settingsManager.get().settings.playProjectPlusWith === "emissary"
        ? "emissary"
        : "dolphin";
    let playbackInstance = this.playbackDolphinInstances.get(id);
    if (playbackInstance && (this.playbackEngines.get(id) ?? "dolphin") !== engine) {
      // Settings > Game changed while it was open: the next request opens the other one.
      log.info(`Restarting the playback in ${engine === "emissary" ? "EmissaryRecomp" : "Dolphin"}`);
      playbackInstance.replaced = true;
      await this._stopPlayback(id, playbackInstance);
      playbackInstance = undefined;
    }
    if (playbackInstance && (this.playbackReleases.get(id) ?? null) !== release) {
      // Its card is another Project+ release's or mod's: the game's files are read at boot, so it starts again.
      const nextLabel = modCard
        ? modCard.card.build.name
        : `Project+ ${release ?? this.pplusVersions().currentRelease}`;
      log.info(`Restarting the playback Dolphin for ${nextLabel}`);
      playbackInstance.replaced = true;
      await this._stopPlayback(id, playbackInstance);
      playbackInstance = undefined;
    }
    if (playbackInstance && render && this.renderSettings.get(id) !== JSON.stringify(render)) {
      // (Its music and resolution are on its command line.)
      playbackInstance.replaced = true;
      await this._stopPlayback(id, playbackInstance);
      playbackInstance = undefined;
    }
    if (!playbackInstance) {
      await this.launchGate();
      const isoPath =
        modCard && (await fileExists(modCard.mod.discPath)) ? modCard.mod.discPath : await this._getIsoPath();
      Preconditions.checkExists(isoPath, "No Brawl disc image set. Choose one in Settings > Game.");
      await this.ensureNetplayUserFolder();
      if (modCard) {
        // A mod's replay plays on its own card: of Project+'s release only what a mod needs, as its Play gets.
        await this._ensureModBootFiles(netplayInstallation);
      } else {
        await this._ensureProjectPlusFiles(netplayInstallation);
        await netplayInstallation.assertProjectPlusFiles();
      }
      // The template is in the netplay folder (also when Settings moved it), not in userData
      const storeDir = projectPlusStoreFolder(this.netplayFolder());
      // No player's save is there: one without the template's unlocks (the game's own, made at its
      // "Create save file" prompt) is replaced, or vBrawl announces every character after a game.
      // Not while another playback Dolphin has it open.
      await this._ensureBrawlSave(playbackInstallation, storeDir, {
        withUnlocks: render != null || this.playbackDolphinInstances.size === 0,
      });
      await playbackInstallation.addGamePath(path.dirname(isoPath));
      await playbackInstallation.setDefaultIso(isoPath);
      if (modCard) {
        const settings = plusFamilyGameSettings(modCard.card);
        if (settings) {
          const file = path.join(playbackInstallation.userFolder, settings.file);
          await mkdir(path.dirname(file), { recursive: true });
          await writeFile(file, settings.text);
        }
      }
      // The launcher's Music setting: off applies P+'s Music Off code here too. (A render's is the
      // job's, on its command line.)
      if (!render) {
        // And chat as in the game (spectator chat): Disable Chat, and the key that opens the box.
        await playbackInstallation.updateSettings({
          enableMusic: this.settingsManager.getEnableMusic(),
          disableChat: this.settingsManager.getDisableChat(),
          // Replays and spectated games show every player's controller.
          inputDisplay: this.settingsManager.getInputDisplay(),
        });
        const chatKey = await netplayInstallation.getChatKey().catch(() => "");
        if (chatKey) {
          await playbackInstallation.setChatKey(chatKey);
        }
      }
      // A Play Dolphin (a game, a queue, a room) may have the card open: spectating then shares it.
      const inUse = this.netplayDolphinInstance != null || this.playbackDolphinInstances.size > 0;
      const sdCardImage = modCard
        ? await this._preparePlusFamilySdCard(modCard.mod.sdPath!, modCard.card, DolphinLaunchType.PLAYBACK, inUse)
        : await this._withProgress(DolphinLaunchType.PLAYBACK, "prepareSdCard", (onProgress) =>
            release
              ? this._releaseCard(netplayInstallation, release, onProgress)
              : this._installOnlinePlugin(netplayInstallation, true, inUse, onProgress),
          );
      this.playbackReleases.set(id, release);
      const bootFile = modCard ? modCard.card.bootFile : netplayInstallation.netplayLauncherDol;
      // The texture pack Play shows (playback_textures.ts): replays, highlights, spectating, renders.
      const textures = modCard
        ? await findModTextures(modCard.mod, playbackInstallation.userFolder).catch((err) => {
            log.warn(`Could not look for ${modCard.card.build.name}'s custom textures: ${err}`);
            return null;
          })
        : await findPlaybackTextures(netplayInstallation.userFolder, playbackInstallation.userFolder).catch((err) => {
            log.warn(`Could not look for the netplay Dolphin's custom textures: ${err}`);
            return null;
          });
      const params = buildPlaybackDolphinArgs({
        userArgs: playbackInstallation.userArgs(),
        sdCardImage,
        bootFile,
        textures,
        testMode: readTestMode(process.env, app.isPackaged),
      });
      if (render) {
        params.push(...buildRenderDolphinArgs(render));
        this.renderSettings.set(id, JSON.stringify(render));
      }
      // The playback NAND must have a Brawl save, or P+ asks to create one before every first replay
      await this._checkBrawlSave(playbackInstallation, storeDir);
      const recomp =
        engine === "emissary" && sdCardImage
          ? await this._emissaryPlayback(
              sdCardImage,
              playbackInstallation,
              dolphinPath,
              modCard ? { folder: modCard.card.build.folder, bootFile } : { bootFile },
            )
          : null;
      if (recomp) {
        log.info(
          `Launching EmissaryRecomp ${recomp.version} for playback at path: ${recomp.exe} ` +
            `(BRAWL_ONLINE_CORE=${recomp.env.BRAWL_ONLINE_CORE})`,
        );
        playbackInstance = new PlaybackDolphinInstance(recomp.exe, [], {
          env: recomp.env,
          cwd: path.dirname(recomp.exe),
          ignoreOutput: true,
          commEnv: "BRAWL_ONLINE_REPLAY_COMM",
        });
      } else {
        log.info(`Launching playback dolphin at path: ${dolphinPath} ${params.join(" ")}`);
        playbackInstance = new PlaybackDolphinInstance(dolphinPath, params);
      }
      this.playbackEngines.set(id, engine);
      const created = playbackInstance;
      const emissary = recomp ? this.emissary?.() : undefined;
      emissary?.setPlaybackRunning(true);
      playbackInstance.on("close", async (exitCode) => {
        emissary?.setPlaybackRunning(false);
        this.eventSubject.next({
          type: DolphinEventType.CLOSED,
          instanceId: id,
          dolphinType: DolphinLaunchType.PLAYBACK,
          exitCode,
          replaced: created.replaced || undefined,
        });

        // Remove the instance from the map on close (not a newer one started for the same id meanwhile)
        if (this.playbackDolphinInstances.get(id) === created) {
          this.playbackDolphinInstances.delete(id);
          this.playbackReleases.delete(id);
          this.renderSettings.delete(id);
          this.playbackEngines.delete(id);
        }
      });
      playbackInstance.on("error", (err: Error) => {
        log.error(err);
        throw err;
      });
      // A replay from another version: ask, as §6.5 of docs/design/replays.md says.
      const instance = playbackInstance;
      // (A render gives up instead: the player chose before it was queued.)
      instance.onNeedsPlayAnyway = render
        ? null
        : (status) => {
            log.info(`Replay refused: ${status.error ?? ""}`);
            void dialog
              .showMessageBox({
                type: "question",
                buttons: ["Play anyway", "Cancel"],
                defaultId: 1,
                cancelId: 1,
                title: "Replay",
                message: "This replay may not play as it was played.",
                detail: `${status.error ?? "It was recorded with another version."}\n\nPlay it anyway?`,
              })
              .then(({ response }) => (response === 0 ? instance.playAnyway() : undefined))
              .catch((err) => log.error(err));
          };

      instance.onStatus = (status) => {
        this.eventSubject.next({ type: DolphinEventType.PLAYBACK_STATUS, instanceId: id, status });
      };

      this.playbackDolphinInstances.set(id, playbackInstance);
    }

    try {
      if (!render && id !== "configure") {
        await playbackInstance.writeOverlay(this.playbackOverlay).catch((err) => log.warn(`overlay: ${err}`));
      }
      await playbackInstance.play(replayComm);
      // A replay (not a list's highlight, a spectated game or a render): its stars as soon as they are known.
      if (!render && (replayComm.mode === "queue" || replayComm.mode === "normal") && !replayComm.marks) {
        void this.addReplayMarks(playbackInstance, replayComm);
      }
    } catch (err) {
      if (err instanceof MacOsRosettaRequiredError) {
        this.eventSubject.next({
          type: DolphinEventType.ERROR,
          errorType: DolphinErrorType.ROSETTA_REQUIRED,
          dolphinType: DolphinLaunchType.PLAYBACK,
        });
      }
      throw err;
    }
  }

  /**
   * Starts the netplay Dolphin. It boots P+ when the Play button is set to (`launchGameOnPlay`) or
   * when `bootGame` says so: a hand-off (an invite, a room, Create room) leaves a request only a
   * booted game reads, and closing a Dolphin that never booted takes it back.
   */
  async launchNetplayDolphin(opts: { bootGame?: boolean } = {}): Promise<NetplayLaunchResult> {
    try {
      return await this.netplayStarts.run(
        opts.bootGame === true,
        () => this.sdCardStarts.runExclusive(() => this._launchNetplayDolphin(opts)),
        () => log.warn("Play again while the game is starting: waiting for that start"),
      );
    } catch (err) {
      throw await asDiskSpaceError(err, this.netplayFolder(), "the game");
    }
  }

  /**
   * Puts an SD card of another Project+ release aside (kept as `sd (Project+ <release>).raw`) and
   * gets the launcher's release instead, as on the first start (bug report #74).
   */
  async replaceProjectPlusCard(): Promise<void> {
    await this.sdCardStarts.runExclusive(async () => {
      const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
      const release = this._pplusRelease().version;
      const other = await otherProjectPlusBuild(installation.sdCardImage, release);
      if (other) {
        const kept = await setAsideProjectPlusCard(installation.userFolder, other);
        log.warn(`The SD card was on Project+ ${other}, not ${release}: kept as ${kept}; getting ${release}`);
      }
      try {
        await this._ensureProjectPlusFiles(installation);
      } catch (err) {
        throw await asDiskSpaceError(err, this.netplayFolder(), "Project+'s game files");
      } finally {
        this._onComplete(DolphinLaunchType.NETPLAY, this._cachedVersion(DolphinLaunchType.NETPLAY));
      }
    });
  }

  private async _launchNetplayDolphin(opts: { bootGame?: boolean }): Promise<NetplayLaunchResult> {
    const launchGameOnPlay = opts.bootGame || this.settingsManager.get().settings.launchGameOnPlay;
    if (this.netplayDolphinInstance) {
      // The one Play started moments ago has no game yet either: it stays (bug report #209).
      const start = this.netplayStart;
      if (start && repeatsStart(start, launchGameOnPlay, Date.now())) {
        log.warn(`Play again ${Date.now() - start.at} ms after it started Dolphin: keeping that Dolphin`);
        return { status: "started" };
      }
      // An open Dolphin without a game closes first (closeNetplayIfIdle).
      if (!(await this.closeNetplayIfIdle())) {
        throw new Error(this.netplayOpenMessage());
      }
    }
    this._assertNotMoving();
    this._assertNoBrawlbackMatch();
    await this.launchGate();

    const netplayInstallation = this.getInstallation(DolphinLaunchType.NETPLAY);
    await this._repairBundledDolphin();
    const dolphinPath = await netplayInstallation.findDolphinExecutable();
    // Dolphin without a game (its settings) opens on an old bundled build too.
    await this._assertBrawlOnlineDolphin(DolphinLaunchType.NETPLAY, { forGame: launchGameOnPlay });
    await netplayInstallation.ensureUserFolder();
    await this._updateDolphinSettings(DolphinLaunchType.NETPLAY);

    const testMode = readTestMode(process.env, app.isPackaged);
    let bootFile: string | null = null;
    if (launchGameOnPlay) {
      // Boot P+ the way P+ does: its netplay launcher DOL applies the codeset from the
      // virtual SD card, then boots Dolphin's default ISO (the Brawl disc).
      const isoPath = await this._getIsoPath();
      Preconditions.checkExists(isoPath, "No Brawl disc image set. Choose one in Settings > Game.");
      // P+'s files start-up could not get, or a card that is not P+'s (a blank one Dolphin made,
      // bug report #157): got now, as at start-up. When that fails (no connection), the check
      // below says what is missing; a full disk says so itself.
      try {
        await this._ensureProjectPlusFiles(netplayInstallation);
      } catch (err) {
        if (err instanceof DiskSpaceError || isDiskFull(err)) {
          throw err;
        }
        log.error(`Could not get Project+'s files: ${err instanceof Error ? err.message : String(err)}`);
      } finally {
        this._onComplete(DolphinLaunchType.NETPLAY, this._cachedVersion(DolphinLaunchType.NETPLAY));
      }
      await netplayInstallation.assertProjectPlusFiles();
      // Players on different Project+ releases desync at once (bug report #74).
      const release = this._pplusRelease().version;
      const other = await otherProjectPlusBuild(netplayInstallation.sdCardImage, release);
      if (other) {
        log.warn(`Not starting the game: the SD card is on Project+ ${other}, not ${release}`);
        return { status: "wrongPPlusBuild", cardRelease: other, release };
      }
      const storeDir = projectPlusStoreFolder(this.netplayFolder());
      await ensureNetplaySave(storeDir, netplayInstallation.userFolder);
      await this._ensureBrawlSave(netplayInstallation, storeDir);
      await netplayInstallation.setDefaultIso(isoPath);
      bootFile = netplayInstallation.netplayLauncherDol;
    } else {
      // Dolphin opens without a game and the player boots P+ from it: a Brawl save without its
      // banner.bin is still replaced, which Brawl otherwise answers at every boot with "not enough
      // available space in the Wii System Memory" (bug report #212: an Other Games join refused
      // at once had copied its session's saves over this NAND). Nothing else is touched here.
      const storeDir = projectPlusStoreFolder(this.netplayFolder());
      await ensureNetplaySave(storeDir, netplayInstallation.userFolder).catch(() => false);
      await this._ensureBrawlSave(netplayInstallation, storeDir, { brokenOnly: true });
    }
    // A playback Dolphin (a replay, a spectated game) may have the card open.
    const inUse = this.playbackDolphinInstances.size > 0;
    const sdCardImage = await this._withProgress(DolphinLaunchType.NETPLAY, "prepareSdCard", (onProgress) =>
      this._installOnlinePlugin(netplayInstallation, launchGameOnPlay, inUse, onProgress),
    );
    // "Play Project+ with: EmissaryRecomp": the same card, save and codes, in the recomp instead.
    // When it can't play (not installed, no game files, its update failed, a release that can't
    // play online), Dolphin plays and the player is told why (emissaryFallback).
    let emissaryFallback: EmissaryFallback | undefined;
    if (launchGameOnPlay && sdCardImage && this.settingsManager.get().settings.playProjectPlusWith === "emissary") {
      const started = await this._launchEmissary(sdCardImage, testMode.active ? testMode.dolphinExtraArgs : [], {
        bootFile: netplayInstallation.netplayLauncherDol,
      });
      if ("status" in started) {
        return started;
      }
      emissaryFallback = started.fallback;
    }
    const params = buildNetplayDolphinArgs({
      userArgs: netplayInstallation.userArgs(),
      sdCardImage,
      bootFile,
      testMode,
    });
    log.info(`Launching dolphin at path: ${dolphinPath} ${params.join(" ")}`);

    // Create the Dolphin instance and start it
    const dolphinInstance = new DolphinInstance(dolphinPath, params);
    dolphinInstance.on("close", async (exitCode: number | null, signal: string | null) => {
      try {
        await this._updateLauncherSettings(DolphinLaunchType.NETPLAY);
      } catch (e) {
        log.error("Error encountered updating launcher settings.", e);
      }
      // Closed by the launcher for a Brawlback match (closeNetplayForBrawlback), ended when it did
      // not stop in time: not a crash to tell the player about, whatever its exit code.
      const onPurpose = this.netplayClosedOnPurpose === dolphinInstance;
      if (onPurpose) {
        this.netplayClosedOnPurpose = null;
      }
      this.eventSubject.next({
        type: DolphinEventType.CLOSED,
        dolphinType: DolphinLaunchType.NETPLAY,
        exitCode: onPurpose ? 0 : exitCode,
      });

      this.netplayDolphinInstance = null;
      this.netplayStart = null;
      // A room request the game never picked up must not act on the next start.
      void clearRoomRequest(this.netplayOnlineDir()).catch(() => undefined);
      log.warn(`Dolphin exit code: ${exitCode?.toString(16)}${onPurpose ? " (closed for a Brawlback match)" : ""}`);
      log.warn(`Dolphin exit signal: ${signal}`);
      if (!onPurpose) {
        await this._keepCrashLog(netplayInstallation, exitCode, signal);
      }
    });
    dolphinInstance.on("error", (err: Error) => {
      log.error(err);
      throw err;
    });

    try {
      await dolphinInstance.start();
    } catch (err) {
      if (err instanceof MacOsRosettaRequiredError) {
        this.eventSubject.next({
          type: DolphinEventType.ERROR,
          errorType: DolphinErrorType.ROSETTA_REQUIRED,
          dolphinType: DolphinLaunchType.NETPLAY,
        });
      }
      throw err;
    }
    this.netplayDolphinInstance = dolphinInstance;
    this.netplayIsEmissary = false;
    this.netplayStart = { bootsGame: launchGameOnPlay, at: Date.now() };
    return { status: "started", ...(emissaryFallback ? { emissaryFallback } : {}) };
  }

  /**
   * The `-C` settings a Dolphin start gets, written into `userFolder`'s Config/*.ini for the core in
   * EmissaryRecomp (it reads only those files): the logging every start gets, and `dolphinOverrides`.
   */
  private async _writeCoreConfig(userFolder: string, dolphinOverrides: readonly string[]) {
    const overrides = configIniOverrides([...LOGGING_CONFIG_ARGS, ...dolphinOverrides]);
    for (const file of new Set(overrides.map((o) => o.file))) {
      await IniFile.modify(path.join(userFolder, "Config", file), async (ini) => {
        for (const o of overrides.filter((x) => x.file === file)) {
          ini.getOrCreateSection(o.section).set(o.key, o.value);
        }
        await ini.save();
      });
    }
    return overrides;
  }

  /**
   * EmissaryRecomp for a replay, highlights or a spectated game (when Play plays with it): its
   * playback program (EmissaryRecomp.prepareForPlayback), set up as Play's is (prepareEmissaryLaunch)
   * but in its own UserData, with the playback Dolphin's User folder as the core's
   * (BRAWL_ONLINE_CORE: its settings, Brawl save, the spectated games' folder and the logs) and
   * `sdCardImage`, the card that Dolphin would boot. The caller adds the comm file
   * (BRAWL_ONLINE_REPLAY_COMM). Null when it can't play: the playback Dolphin plays (and the log says why).
   */
  private async _emissaryPlayback(
    sdCardImage: string,
    installation: LocalDolphinInstallation,
    dolphinExe: string,
    game: { folder?: string; bootFile?: string } = {},
  ): Promise<{ exe: string; version: string; env: Record<string, string> } | null> {
    const emissary = this.emissary?.();
    if (!emissary) {
      log.warn("Playing back in Dolphin, not EmissaryRecomp: it isn't set up");
      return null;
    }
    try {
      const prepared = await emissary.prepareForPlayback({ plusFamily: game.folder != null });
      if ("why" in prepared) {
        log.warn(`Playing back in Dolphin, not EmissaryRecomp: ${prepared.why}`);
        return null;
      }
      const testMode = readTestMode(process.env, app.isPackaged);
      await this._writeCoreConfig(installation.userFolder, testMode.active ? testMode.dolphinExtraArgs : []);
      await seedPlaybackUserData(emissary.userData, emissary.playbackUserData);
      const env = await prepareEmissaryLaunch(
        {
          userData: emissary.playbackUserData,
          gameFolder: await emissary.gameRoot(),
          sdCardImage,
          netplaySave: netplaySaveStore(projectPlusStoreFolder(this.netplayFolder())),
          netplayNand: await installation.nandRoot(),
          onlineUserFolder: installation.userFolder,
          folder: game.folder,
          bootFile: game.bootFile,
        },
        (message) => log.info(`(playback) ${message}`),
      );
      // Dolphin's Controllers window over the game (its Controls menu), on the same User folder.
      env.BRAWL_ONLINE_DOLPHIN = dolphinExe;
      return { exe: prepared.exe, version: prepared.version, env };
    } catch (err) {
      log.error(`Playing back in Dolphin, not EmissaryRecomp: ${err instanceof Error ? err.message : err}`);
      return null;
    }
  }

  /**
   * Starts EmissaryRecomp as the netplay game (docs/design/brawl-recompiled.md §8): it is the
   * netplay instance while it runs, so Play and the room hand-off (`User/Online`) treat it as they
   * treat Dolphin; Brawl Online's core in it reads the netplay User folder (BRAWL_ONLINE_CORE).
   * A newer release is downloaded first, with its progress on the Play button
   * (EmissaryRecomp.prepareForPlay). Resolves to why Dolphin plays instead when it can't.
   * `dolphinOverrides`: test mode's `-C` settings, written into Dolphin.ini for the core.
   * `game`: what the netplay Dolphin would boot on that card: the file (BRAWL_ONLINE_BOOT_FILE, the
   * game's build to mm), and for a mod of P+ its folder (whose codeset the recomp installs), its
   * name and what runs when it closes (launchPlusFamilyDolphin); for Project Punch the codeset its
   * file loads and how it plays apart from Play (launchProjectPunch, emissary/launch.ts).
   */
  private async _launchEmissary(
    sdCardImage: string,
    dolphinOverrides: readonly string[],
    game: {
      bootFile?: string;
      folder?: string;
      name?: string;
      catalogId?: string;
      /** mm's id of the mod of Project+ it is (netplayPlusFamily). */
      plusFamily?: string;
      onClose?: () => void | Promise<void>;
    } & Pick<EmissaryLaunchInput, "codeset" | "cardWrites" | "presentAtCopy"> = {},
  ): Promise<NetplayLaunchResult | { fallback: EmissaryFallback }> {
    const emissary = this.emissary?.();
    if (!emissary) {
      return { fallback: { reason: "status", status: "notInstalled" } };
    }
    const jobProgress = (job: EmissaryJob): [number, number] => (job.total > 0 ? [job.current, job.total] : [1, 1]);
    const prepared = await this._withProgress(DolphinLaunchType.NETPLAY, "updateEmissary", (onProgress) =>
      emissary.prepareForPlay((job) => onProgress(...jobProgress(job)), { plusFamily: game.folder != null }),
    );
    if ("fallback" in prepared) {
      log.warn(`Playing with Dolphin, not EmissaryRecomp: ${JSON.stringify(prepared.fallback)}`);
      return prepared;
    }
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    // Its core reads the input delay from the same Dolphin.ini: Match Offline plays a frame less when it interpolates.
    const interpolates = await emissary.interpolates();
    await installation.updateSettings(this._inputDelayForGame(interpolates));
    if (interpolates) {
      log.info(
        `EmissaryRecomp interpolates: input delay ${this.settingsManager.getGameInputDelay(true)}, ` +
          `offline ${this.settingsManager.getOfflineDelayFrames(true)}`,
      );
    }
    const overrides = await this._writeCoreConfig(installation.userFolder, dolphinOverrides);
    if (dolphinOverrides.length) {
      log.info(
        `EmissaryRecomp (test mode): Config gets ${overrides.map((o) => `${o.file} ${o.section}.${o.key}`).join(", ")}`,
      );
    }
    const env = await prepareEmissaryLaunch(
      {
        userData: emissary.userData,
        gameFolder: await emissary.gameRoot(),
        sdCardImage,
        netplaySave: netplaySaveStore(projectPlusStoreFolder(this.netplayFolder())),
        netplayNand: await installation.nandRoot(),
        onlineUserFolder: installation.userFolder,
        folder: game.folder,
        bootFile: game.bootFile,
        codeset: game.codeset,
        cardWrites: game.cardWrites,
        presentAtCopy: game.presentAtCopy,
      },
      (message) => log.info(message),
    );
    // Dolphin's Controllers window, which the recomp opens over the game (its Controls menu): the
    // netplay Dolphin, on the same User folder, as configureDolphin starts it.
    const dolphinExe = await installation.findDolphinExecutable().catch((err) => {
      log.warn(`EmissaryRecomp: no netplay Dolphin for its Controllers window: ${err}`);
      return null;
    });
    if (dolphinExe) {
      env.BRAWL_ONLINE_DOLPHIN = dolphinExe;
    }
    const exe = prepared.exe;
    log.info(
      `Launching EmissaryRecomp ${prepared.version}${game.name ? ` for ${game.name}` : ""} at path: ${exe} ` +
        `(BRAWL_ONLINE_CORE=${env.BRAWL_ONLINE_CORE}, BRAWL_ONLINE_BOOT_FILE=${env.BRAWL_ONLINE_BOOT_FILE ?? "none"})`,
    );
    const instance = new DolphinInstance(exe, [], { env, cwd: path.dirname(exe), ignoreOutput: true });
    instance.on("close", (exitCode: number | null, signal: string | null) => {
      emissary.setRunning(false);
      // Closed for a Brawlback match (closeNetplayForBrawlback): not a crash, whatever its exit code.
      const onPurpose = this.netplayClosedOnPurpose === instance;
      if (onPurpose) {
        this.netplayClosedOnPurpose = null;
      }
      this.eventSubject.next({
        type: DolphinEventType.CLOSED,
        dolphinType: DolphinLaunchType.NETPLAY,
        exitCode: onPurpose ? 0 : exitCode,
      });
      if (this.netplayDolphinInstance === instance) {
        this.netplayDolphinInstance = null;
        this.netplayIsEmissary = false;
        this.netplayOtherGame = null;
        this.netplayPlusFamily = null;
        this.netplayCatalogId = null;
        this.netplayStart = null;
      }
      void clearRoomRequest(this.netplayOnlineDir()).catch(() => undefined);
      log.warn(`EmissaryRecomp exit code: ${exitCode?.toString(16)}, signal: ${signal}`);
      // Its core's log, out of the rotation the next Dolphin starts (crash_log.ts).
      void keepEmissaryLog(path.join(installation.userFolder, "Logs"))
        .then((kept) => kept && log.info(`Kept the EmissaryRecomp run's core log as ${kept}`))
        .catch((e) => log.error("Could not keep the EmissaryRecomp run's core log.", e));
      void Promise.resolve(game.onClose?.()).catch((err) => log.error(err));
    });
    instance.on("error", (err: Error) => log.error(err));
    try {
      await instance.start();
    } catch (err) {
      await Promise.resolve(game.onClose?.()).catch(() => undefined);
      throw err;
    }
    emissary.setRunning(true);
    this.netplayDolphinInstance = instance;
    this.netplayIsEmissary = true;
    this.netplayOtherGame = game.name ?? null;
    this.netplayPlusFamily = game.plusFamily ?? null;
    this.netplayCatalogId = game.catalogId ?? null;
    this.netplayStart = { bootsGame: true, at: Date.now() };
    return { status: "started" };
  }

  /**
   * Starts our Dolphin for a Brawl Mods room (docs/design/brawl-mods.md §3): the build instead of
   * P+ (no P+ files, no online plugin on its SD card), and the room to open or join. It is the
   * netplay Dolphin (its User folder, the login): Play and a mod room do not run at once.
   * `onClose` runs when it exits. A null `room` plays the game offline, on `offline`'s save (mods_args.ts).
   */
  async launchModsDolphin(
    build: ModBuild,
    room: ModsRoomArg | null,
    onClose?: () => void | Promise<void>,
    offline?: ModsOfflineSaves,
  ) {
    Preconditions.checkState(this.netplayDolphinInstance == null, this.netplayOpenMessage());
    this._assertNoBrawlbackMatch();
    await this.launchGate();
    // A downloaded game's card plays here as it came: our online files come off it first. Played alone, a mod of
    // P+ keeps one: its netplay Code Menu's activation as its offline menu has it (bug report #705: vBrawl and Combo
    // Mode have it OFF there, and their Netplay Launcher is the only one the store has). A room keeps the card's own.
    await this._plainDownloadedCard(build.sdPath, room ? [] : await this._offlineCodeMenuFix(build));
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    await this._repairBundledDolphin();
    const dolphinPath = await installation.findDolphinExecutable();
    await this._assertBrawlOnlineDolphin(DolphinLaunchType.NETPLAY);
    await installation.ensureUserFolder();
    await this._updateDolphinSettings(DolphinLaunchType.NETPLAY);
    await clearModRoomFiles(this.netplayOnlineDir());
    // Builds' saves that started from P+'s save go, once (mods/template_saves.ts).
    await clearTemplateSeededSaves(installation.userFolder, (message) => log.warn(message)).catch((err) =>
      log.error(`Could not clear the builds' saves made from P+'s save: ${err}`),
    );
    const textures = await findModTextures(build, installation.userFolder).catch((err) => {
      log.warn(`Could not look for the mod folder's HD textures: ${err}`);
      return null;
    });
    if (textures) {
      log.info(`HD textures from the mod's own Dolphin folder: ${textures.loadPath}`);
    }
    // A mod that is only an SD card: its codes out of the card, for Dolphin to install (docs/design/sd-only-mods.md).
    const codes = activeCardCodes(build);
    const cardCodes = codes
      ? await extractCardCodes(build.sdPath!, codes, path.join(installation.userFolder, "CardCodes"))
      : null;
    if (codes) {
      log.info(`The SD card's codes: ${codes.gct}${codes.config ? ` with ${codes.config}` : ""}`);
    }
    const params = buildModsDolphinArgs({
      userArgs: installation.userArgs(),
      build,
      textures,
      cardCodes,
      room,
      offline,
      testMode: readTestMode(process.env, app.isPackaged),
    });
    log.info(
      `Launching dolphin for ${
        room ? "a Brawl Mods room" : "an Other Games game offline"
      } at path: ${dolphinPath} ${params.join(" ")}`,
    );
    const dolphinInstance = new DolphinInstance(dolphinPath, params);
    dolphinInstance.on("close", async (exitCode: number | null, signal: string | null) => {
      this.netplayDolphinInstance = null;
      this.netplayOtherGame = null;
      this.netplayPlusFamily = null;
      this.eventSubject.next({ type: DolphinEventType.CLOSED, dolphinType: DolphinLaunchType.NETPLAY, exitCode });
      log.warn(`Dolphin (Brawl Mods) exit code: ${exitCode?.toString(16)}, signal: ${signal}`);
      // The room file's last words first (why a join failed), then it goes.
      await Promise.resolve(onClose?.()).catch((err) => log.error(err));
      void clearModRoomFiles(this.netplayOnlineDir()).catch(() => undefined);
      await this._keepCrashLog(installation, exitCode, signal);
    });
    dolphinInstance.on("error", (err: Error) => {
      log.error(err);
    });
    try {
      await dolphinInstance.start();
    } catch (err) {
      if (err instanceof MacOsRosettaRequiredError) {
        this.eventSubject.next({
          type: DolphinEventType.ERROR,
          errorType: DolphinErrorType.ROSETTA_REQUIRED,
          dolphinType: DolphinLaunchType.NETPLAY,
        });
      }
      throw err;
    }
    this.netplayDolphinInstance = dolphinInstance;
    this.netplayOtherGame = build.name;
  }

  /** The Project+ release Play is on (Project Punch's card is made from the card on it). */
  pplusReleaseVersion(): string {
    return this._pplusRelease().version;
  }

  /** P+'s Netplay Launcher in the netplay User folder: what Play and a mod of P+ boot. */
  netplayLauncherDol(): string {
    return this.getInstallation(DolphinLaunchType.NETPLAY).netplayLauncherDol;
  }

  /** P+'s plain SD card in the netplay User folder: Project Punch's card is copied from it. */
  plainSdCardImage(): string {
    return this.getInstallation(DolphinLaunchType.NETPLAY).sdCardImage;
  }

  /**
   * Starts Project Punch's own SD card (project_punch/project_punch.ts): P+ through its Offline
   * Launcher, no online plugin on the card, so nothing online runs. It plays where Play plays
   * ("Play Project+ with", bug report #614): in EmissaryRecomp with the Offline Launcher's codeset
   * (emissary/launch.ts), else, or when the recomp can't (emissaryFallback, as Play), in the netplay
   * Dolphin. Either is the netplay game (its User folder, the Brawl save): Play and Project Punch do
   * not run at once. `onClose` runs when it exits.
   */
  async launchProjectPunch(
    sdCardImage: string,
    onClose?: () => void,
  ): Promise<{ emissaryFallback?: EmissaryFallback }> {
    if (this.netplayDolphinInstance && !(await this.closeNetplayForOtherGame())) {
      throw new Error(this.netplayOpenMessage());
    }
    Preconditions.checkState(this.netplayDolphinInstance == null, this.netplayOpenMessage());
    this._assertNotMoving();
    this._assertNoBrawlbackMatch();
    await this.launchGate();
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    await this._repairBundledDolphin();
    const dolphinPath = await installation.findDolphinExecutable();
    await this._assertBrawlOnlineDolphin(DolphinLaunchType.NETPLAY);
    await installation.ensureUserFolder();
    await this._updateDolphinSettings(DolphinLaunchType.NETPLAY);
    const isoPath = await this._getIsoPath();
    Preconditions.checkExists(isoPath, "No Brawl disc image set. Choose one in Settings > Game.");
    const storeDir = projectPlusStoreFolder(this.netplayFolder());
    await ensureNetplaySave(storeDir, installation.userFolder);
    await this._ensureBrawlSave(installation, storeDir);
    await installation.setDefaultIso(isoPath);
    const offlineDol = path.join(installation.userFolder, "Launcher", PPLUS_OFFLINE_LAUNCHER_DOL);
    const offline = await fileExists(offlineDol);
    const bootFile = offline ? offlineDol : installation.netplayLauncherDol;
    const testMode = readTestMode(process.env, app.isPackaged);
    let emissaryFallback: EmissaryFallback | undefined;
    if (this.settingsManager.get().settings.playProjectPlusWith === "emissary") {
      const started = await this._launchEmissary(sdCardImage, testMode.active ? testMode.dolphinExtraArgs : [], {
        bootFile,
        codeset: offline ? OFFLINE_CODESET : NETPLAY_CODESET,
        // Its settings on its card, as in Dolphin; its training menu is drawn after Brawl's frame-end token.
        cardWrites: true,
        presentAtCopy: true,
        name: "Project Punch",
        onClose,
      });
      if ("status" in started) {
        return {};
      }
      emissaryFallback = started.fallback;
    }
    const params = buildNetplayDolphinArgs({
      userArgs: installation.userArgs(),
      sdCardImage,
      bootFile,
      testMode,
    });
    log.info(`Launching dolphin for Project Punch at path: ${dolphinPath} ${params.join(" ")}`);
    const dolphinInstance = new DolphinInstance(dolphinPath, params);
    dolphinInstance.on("close", async (exitCode: number | null, signal: string | null) => {
      try {
        await this._updateLauncherSettings(DolphinLaunchType.NETPLAY);
      } catch (e) {
        log.error("Error encountered updating launcher settings.", e);
      }
      this.netplayDolphinInstance = null;
      this.netplayOtherGame = null;
      this.netplayPlusFamily = null;
      this.eventSubject.next({ type: DolphinEventType.CLOSED, dolphinType: DolphinLaunchType.NETPLAY, exitCode });
      log.warn(`Dolphin (Project Punch) exit code: ${exitCode?.toString(16)}, signal: ${signal}`);
      await Promise.resolve(onClose?.()).catch((err) => log.error(err));
      await this._keepCrashLog(installation, exitCode, signal);
    });
    dolphinInstance.on("error", (err: Error) => {
      log.error(err);
    });
    try {
      await dolphinInstance.start();
    } catch (err) {
      await Promise.resolve(onClose?.()).catch(() => undefined);
      if (err instanceof MacOsRosettaRequiredError) {
        this.eventSubject.next({
          type: DolphinEventType.ERROR,
          errorType: DolphinErrorType.ROSETTA_REQUIRED,
          dolphinType: DolphinLaunchType.NETPLAY,
        });
      }
      throw err;
    }
    this.netplayDolphinInstance = dolphinInstance;
    this.netplayIsEmissary = false;
    this.netplayOtherGame = "Project Punch";
    return emissaryFallback ? { emissaryFallback } : {};
  }

  /**
   * Starts the netplay Dolphin on a mod of Project+ in the P+ online flow (mods/plus_family.ts,
   * docs/design/pplus-mods.md §4): the downloaded game's one SD card with our plugin written into it
   * (install/sd_card_in_place.ts; never a card the player added), booted from P+'s
   * Netplay Launcher on the build's disc (a build with launchers of its own, REX: the game's, with
   * MMU emulation off: plus_family.ts plusFamilyGameSettings). The game then names its build to mm itself, which pairs
   * it and admits it to rooms only with the same build. A build that is not a supported release
   * (another mod, another release, no card) is not started: `unsupported`.
   * It is the netplay Dolphin (its User folder, the login): Play and a mod do not run at once.
   * As Play: one start at a time (the first start copies a card of several GB, and a second
   * call meanwhile would pass the "no Dolphin open" check too and start another Dolphin on the
   * same User folder and card). A call for the same game while one runs gets that start's
   * result; Play, a playback or another game waits for it.
   */
  async launchPlusFamilyDolphin(
    build: ModBuild,
    onClose?: () => void | Promise<void>,
  ): Promise<PlusFamilyLaunchResult> {
    try {
      return await this.plusFamilyStarts.run(
        build.id,
        () => this.sdCardStarts.runExclusive(() => this._launchPlusFamilyDolphin(build, onClose)),
        () => log.warn(`${build.name} is asked for again while it is starting: waiting for that start`),
      );
    } catch (err) {
      throw await asDiskSpaceError(err, this.netplayFolder(), "the game");
    }
  }

  /**
   * The games an Unranked or Ranked search started from the launcher plays (docs/design/game-switch.md §4.6): each
   * one's SD card with the online plugin (made now when it is not there yet: a first copy of a mod's card can take a
   * while), its boot file and its key, in `<User>/Online/search-games.json`, which the game reads for every search
   * and its character select's games button changes. A game that can't be set up is left out. Returns the names of
   * the games in the list. Empty `ids`: the list is cleared (a Launch or a search of one game).
   */
  /**
   * The match a search of several games found in a game this Dolphin could not switch to by itself (game-status.json
   * `switchTo`, docs/design/game-switch.md §4.3), as mm's id of that game and the mode, or null. `at` tells one
   * request from the next.
   */
  async gameSwitchRequest(): Promise<{ gameId: string; mode: "unranked" | "ranked"; at: string } | null> {
    if (!this.netplayDolphinInstance) {
      return null;
    }
    const read = await readGameStatus(this.netplayOnlineDir());
    if (read.kind !== "fresh") {
      return null;
    }
    const s = (read.status as { switchTo?: { game?: unknown; mode?: unknown; at?: unknown } }).switchTo;
    if (!s || typeof s.game !== "string" || typeof s.at !== "string") {
      return null;
    }
    const gameId = s.game.startsWith("Project+:") ? PPLUS_ONLINE_GAME : replayModBuild(s.game)?.id;
    if (!gameId) {
      return null;
    }
    return { gameId, mode: s.mode === "ranked" ? "ranked" : "unranked", at: s.at };
  }

  /**
   * Game `id` (mm's) ready to play online as Play would set it up: its card with the online plugin, its boot file and
   * its build key, and the Dolphin settings a build with its own launcher boots with (a game switch can boot it in the
   * open Dolphin, so they are written ahead). Null when it is not installed.
   */
  private async _onlineGameSetup(
    id: string,
    /** False for the snapshots made ahead: a card copy it makes is not shown on the Play button. */
    shown = true,
  ): Promise<{ key: string; name: string; card: string; boot: string; folder?: string } | null> {
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    const inUse = this.playbackDolphinInstances.size > 0;
    if (id === PPLUS_ONLINE_GAME) {
      const boot = installation.netplayLauncherDol;
      const card = await this._installOnlinePlugin(installation, false, inUse);
      const key = card ? await cardKey(card, "Project+", boot) : null;
      return card && key ? { key, name: onlineGame(PPLUS_ONLINE_GAME).name, card, boot } : null;
    }
    for (const build of this.modBuilds?.() ?? []) {
      if (build.missing || !build.sdPath) {
        continue;
      }
      const card = await identifyPlusFamilyCard(build, installation.netplayLauncherDol);
      if (card?.build.id !== id) {
        continue;
      }
      const settings = plusFamilyGameSettings(card);
      if (settings) {
        const file = path.join(installation.userFolder, settings.file);
        await mkdir(path.dirname(file), { recursive: true });
        await writeFile(file, settings.text);
      }
      const sdCardImage = await this._preparePlusFamilySdCard(
        build.sdPath,
        card,
        DolphinLaunchType.NETPLAY,
        inUse,
        shown,
      );
      return {
        key: card.key,
        name: plainBuildName(card.build),
        card: sdCardImage,
        boot: card.bootFile,
        folder: card.build.folder,
      };
    }
    return null;
  }

  private snapshotMakers: SnapshotMakers | null = null;

  /**
   * Game switch snapshots made ahead (snapshot_makers.ts, docs/design/game-switch.md §4.4): while no game runs, each
   * installed game that plays online gets one, made by a hidden Dolphin of its own. Once the launcher is up.
   */
  startSnapshotMakers(): void {
    if (this.snapshotMakers) {
      return;
    }
    const dir = () => path.join(this.netplayUserFolder(), "Online", "game-switch");
    this.snapshotMakers = new SnapshotMakers({
      busy: () =>
        this.netplayDolphinInstance != null ||
        this.playbackDolphinInstances.size > 0 ||
        this.brawlbackMatch() ||
        (this.renderQueue?.busy ?? false),
      targets: () => this._snapshotTargets(),
      inputs: (target) => this._snapshotInputs(target),
      snapshotPath: (target) => path.join(dir(), target.engine, `${snapshotKeyFile(target.key)}.sav`),
      make: (target, signal) =>
        target.engine === "emissary"
          ? this._makeEmissarySnapshot(target, signal)
          : this._makeDolphinSnapshot(target, signal),
      recordFile: () => path.join(dir(), "made.json"),
      // In the log a bug report sends (warnings): when makers ran and how they ended.
      log: (message) => log.warn(message),
    });
    const makers = this.snapshotMakers;
    // A maker plays a game's card: after the start's move to one card per game, and after what an earlier launcher's
    // makers left behind is cleared (a maker still running, an oversized log).
    void this.cardMigration
      .finally(() => this._clearLeftoverMakers().catch((err) => log.warn(`Leftover snapshot makers: ${err}`)))
      .finally(() => makers.start());
    setInterval(() => void this._snapshotRequest().catch((err) => log.error(err)), 500);
  }

  /**
   * Once at the start (dolphin/leftover_makers.ts): kills the snapshot makers an earlier launcher left running (one
   * that quit while its maker ran), then deletes the logs far past their size in the makers' and EmissaryRecomp's
   * Logs folders (board card, 2026-12-15: a Linux maker left running wrote a 56 GiB console.log).
   */
  private async _clearLeftoverMakers(): Promise<void> {
    const emissary = this.emissary?.();
    const dolphinMaker = path.join(this.netplayFolder(), "snapshot-maker");
    const folders = [dolphinMaker, ...(emissary ? [emissary.makerRoot] : [])];
    const say = (message: string) => log.warn(message);
    await endLeftoverMakers(folders, say);
    const roots = [{ folder: path.join(dolphinMaker, "User", "Logs"), own: false }];
    if (emissary) {
      roots.push(
        { folder: path.join(emissary.makerUserData, "Logs"), own: false },
        { folder: path.join(emissary.userData, "Logs"), own: true },
        { folder: path.join(emissary.playbackUserData, "Logs"), own: true },
      );
    }
    const freed = await deleteOversizedLogs(roots, say);
    if (freed > 0) {
      say(`Oversized logs deleted: ${(freed / 1024 ** 3).toFixed(1)} GB freed`);
    }
  }

  /** The start's move to one card per game (`startCardMigration`): a game's card waits for it. */
  private cardMigration: Promise<void> = Promise.resolve();

  /**
   * Once at the start, before anything plays: one SD card per downloaded game (mods/stale_card_copies.ts). Each copy
   * of a mod's card an older launcher made (`pponline-sd-<id>`, 8 GB for Cobalt X or REX) takes its game's card's place
   * when it was made from it, else is deleted; EmissaryRecomp's links to a deleted one, and its links that are the last
   * name of a card (an older card it still held after an update), go too.
   */
  startCardMigration(): Promise<void> {
    this.cardMigration = this._oneCardPerGame().catch((err) =>
      log.warn(`One SD card per game: ${err instanceof Error ? err.message : String(err)}`),
    );
    return this.cardMigration;
  }

  private async _oneCardPerGame(): Promise<void> {
    // (nothing plays at the start; the bundled Dolphin's install that may run then touches no card)
    if (
      this.netplayDolphinInstance != null ||
      this.playbackDolphinInstances.size > 0 ||
      this.brawlbackMatch() ||
      this.movingGameFiles
    ) {
      return;
    }
    const netplay = this.netplayFolder();
    const gamesDir = this.gamesFolder();
    // A shared games folder (tools/staging) is never written: its cards' copies stay the profile's own.
    const shared = await this._gamesShared();
    const copies = (await planCardCopies(netplay, gamesDir)).filter((c) => !(shared && c.takes));
    const emissary = this.emissary?.();
    const links = emissary ? [...this._emissaryCardLinks(), path.join(emissary.makerUserData, "sd.raw")] : [];
    const say = (message: string) => log.warn(message);
    for (const copy of copies) {
      const bytes = (await fs.promises.stat(copy.image).catch(() => null))?.size ?? 0;
      const gb = `${(bytes / 1024 ** 3).toFixed(1)} GB`;
      if (copy.takes) {
        try {
          // The card's own files first (from the card as it came), then the copy in the card's place.
          await recordCardInPlace(copy.takes.card, copy.takes.original, copy.takes.written);
          await fs.promises.rename(copy.image, copy.takes.card);
          if (copy.takes.own) {
            await adoptOwnGame(copy.takes.own, say);
          }
          say(`The SD card copy ${copy.dir} is now ${copy.takes.card}: ${copy.why} (${gb} freed)`);
        } catch (err) {
          say(`Could not put ${copy.image} in ${copy.takes.card}'s place: ${err instanceof Error ? err.message : err}`);
          continue;
        }
      } else {
        // EmissaryRecomp's links to it go with it (they would keep its bytes).
        const id = await fileId(copy.image);
        for (const link of id ? links : []) {
          if ((await fileId(link)) === id) {
            await fs.promises.rm(link, { force: true }).catch(() => undefined);
          }
        }
        try {
          await fs.promises.rm(copy.image, { force: true });
        } catch (err) {
          say(`Could not delete ${copy.image}: ${err instanceof Error ? err.message : err}`);
          continue;
        }
        say(`Deleted the SD card copy ${copy.dir} (${gb}): ${copy.why}`);
      }
      await fs.promises.rm(copy.dir, { recursive: true, force: true }).catch(() => undefined);
    }
    await this._onePPlusCard(links, say);
    await releaseOwnGames(gamesDir, say).catch((err) => say(`The games that were the player's own copies: ${err}`));
    // An EmissaryRecomp link that is its card's last name holds a card nothing else has (one replaced since).
    for (const link of links) {
      const st = await fs.promises.stat(link).catch(() => null);
      if (st && st.nlink === 1) {
        await fs.promises.rm(link, { force: true }).catch(() => undefined);
        say(`Deleted EmissaryRecomp's ${link} (${(st.size / 1024 ** 3).toFixed(1)} GB): no game has that card now`);
      }
    }
  }

  /**
   * P+'s copy (`pponline-sd/sd.raw`, made by installPluginOnSdCard) takes the place of P+'s card when it was made from
   * the card as it is now (no other release's files on it), else is deleted with EmissaryRecomp's links to it.
   */
  private async _onePPlusCard(links: string[], say: (message: string) => void): Promise<void> {
    const dir = patchedSdCardFolder(this.netplayFolder());
    const image = path.join(dir, "sd.raw");
    const copy = await fs.promises.stat(image).catch(() => null);
    if (!copy) {
      await fs.promises.rm(dir, { recursive: true, force: true }).catch(() => undefined);
      return;
    }
    const card = this.getInstallation(DolphinLaunchType.NETPLAY).sdCardImage;
    const gb = `${(copy.size / 1024 ** 3).toFixed(1)} GB`;
    let manifest: {
      version?: number;
      source?: { path?: string; size?: number; mtimeMs?: number };
      plugin?: { sha256?: string; sdPath?: string };
      variant?: string;
    } | null = null;
    try {
      manifest = JSON.parse(await fs.promises.readFile(path.join(dir, "manifest.json"), "utf8"));
    } catch {
      // none: deleted below
    }
    const src = await fs.promises.stat(card).catch(() => null);
    const whole =
      !!manifest &&
      manifest.version === 1 &&
      !manifest.variant &&
      !!src &&
      typeof manifest.plugin?.sha256 === "string" &&
      typeof manifest.plugin?.sdPath === "string" &&
      path.resolve(manifest.source?.path ?? "") === path.resolve(card) &&
      manifest.source?.size === src.size &&
      manifest.source?.mtimeMs === src.mtimeMs &&
      copy.size === src.size;
    if (whole) {
      try {
        await recordCardInPlace(card, card, [{ sdPath: manifest!.plugin!.sdPath!, sha256: manifest!.plugin!.sha256! }]);
        await fs.promises.rename(image, card);
        say(`P+'s SD card copy ${image} is now ${card} (${gb} freed)`);
      } catch (err) {
        say(`Could not put ${image} in ${card}'s place: ${err instanceof Error ? err.message : err}`);
        return;
      }
    } else {
      const id = await fileId(image);
      for (const link of id ? links : []) {
        if ((await fileId(link)) === id) {
          await fs.promises.rm(link, { force: true }).catch(() => undefined);
        }
      }
      try {
        await fs.promises.rm(image, { force: true });
      } catch (err) {
        say(`Could not delete ${image}: ${err instanceof Error ? err.message : err}`);
        return;
      }
      say(`Deleted P+'s SD card copy ${image} (${gb}): not made from P+'s card as it is now`);
    }
    await fs.promises.rm(dir, { recursive: true, force: true }).catch(() => undefined);
  }

  private snapshotRequestAt: string | null = null;
  private snapshotRequestRunning = false;

  /**
   * An open EmissaryRecomp asks for the snapshot of the game mm paired the player in (game-status `makeSnapshot`,
   * core Rooms::AskLauncherSnapshot, docs/design/game-switch.md §4.7): it had none, and holds its card while the
   * hidden maker makes one, then switches to it in place.
   */
  private async _snapshotRequest(): Promise<void> {
    if (this.snapshotRequestRunning || !this.netplayDolphinInstance || !this.netplayIsEmissary) {
      return;
    }
    const read = await readGameStatus(this.netplayOnlineDir());
    if (read.kind !== "fresh") {
      return;
    }
    const r = (read.status as { makeSnapshot?: Record<string, unknown> }).makeSnapshot;
    if (!r || typeof r.game !== "string" || typeof r.at !== "string" || r.at === this.snapshotRequestAt) {
      return;
    }
    if (typeof r.card !== "string" || typeof r.boot !== "string") {
      return;
    }
    this.snapshotRequestAt = r.at;
    this.snapshotRequestRunning = true;
    const abort = new AbortController();
    // (The game gives up on it after 50 s.)
    const timer = setTimeout(() => abort.abort(), 55_000);
    try {
      const target: SnapshotTarget = {
        engine: "emissary",
        key: r.game,
        name: typeof r.name === "string" ? r.name : r.game,
        card: r.card,
        boot: r.boot,
        folder: await this._cardFolder(r.game),
      };
      log.info(`EmissaryRecomp asks for a game switch snapshot of ${target.name}`);
      const started = Date.now();
      const made = await this._makeEmissarySnapshot(target, abort.signal, true);
      log.info(
        made
          ? `The game switch snapshot of ${target.name} was made in ${Date.now() - started} ms`
          : `No game switch snapshot of ${target.name} could be made`,
      );
    } finally {
      clearTimeout(timer);
      this.snapshotRequestRunning = false;
    }
  }

  /** The folder on its card of the mod of Project+ whose build key is `key` (none: Project+'s). */
  private async _cardFolder(key: string): Promise<string | undefined> {
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    for (const build of this.modBuilds?.() ?? []) {
      if (build.missing || !build.sdPath) {
        continue;
      }
      const card = await identifyPlusFamilyCard(build, installation.netplayLauncherDol).catch(() => null);
      if (card?.key === key) {
        return card.build.folder;
      }
    }
    return undefined;
  }

  /** Project+ and each installed mod that plays online, set up as Play would (their cards with the plugin). */
  private async _snapshotTargets(): Promise<SnapshotTarget[]> {
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    const ids = [PPLUS_ONLINE_GAME];
    for (const build of this.modBuilds?.() ?? []) {
      if (build.missing || !build.sdPath) {
        continue;
      }
      const card = await identifyPlusFamilyCard(build, installation.netplayLauncherDol).catch(() => null);
      if (card && !ids.includes(card.build.id)) {
        ids.push(card.build.id);
      }
    }
    // EmissaryRecomp's too once Play plays with it and its release makes them unseen.
    const emissary = this.emissary?.();
    let recomp = false;
    if (emissary && this.settingsManager.get().settings.playProjectPlusWith === "emissary") {
      const prepared = await emissary.prepareForSnapshotMaker().catch((err) => ({ why: String(err) }));
      recomp = "exe" in prepared;
    }
    const targets: SnapshotTarget[] = [];
    for (const id of ids) {
      if (this.netplayDolphinInstance) {
        break;
      }
      try {
        const game = await this._onlineGameSetup(id, false);
        if (game) {
          targets.push({ engine: "dolphin", ...game });
          if (recomp) {
            targets.push({ engine: "emissary", ...game });
          }
        }
      } catch (err) {
        log.info(`No game switch snapshot of ${id}: ${err instanceof Error ? err.message : String(err)}`);
      }
    }
    return orderSnapshotTargets(targets, await this._lastSearchKeys(), recomp ? "emissary" : "dolphin");
  }

  /** The build keys of the last search of several games (search-games.json): the games likeliest to be switched to. */
  private async _lastSearchKeys(): Promise<string[]> {
    try {
      const file = path.join(this.netplayOnlineDir(), "search-games.json");
      const v = JSON.parse(await fs.promises.readFile(file, "utf8")) as { games?: { key?: unknown }[] };
      return (v.games ?? []).map((g) => g.key).filter((k): k is string => typeof k === "string");
    } catch {
      return [];
    }
  }

  /**
   * What else goes into a snapshot: the engine, its settings and the Brawl save, the save as the engine reckons it
   * (saveStamp; an EmissaryRecomp from before it, by the save's newest time).
   */
  private async _snapshotInputs(target: SnapshotTarget): Promise<string[]> {
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    const config = path.join(installation.userFolder, "Config");
    const emissaryExe = target.engine === "emissary" ? await this.emissary?.()?.engine() : null;
    const save = brawlSaveDir(await installation.nandRoot());
    const byContent = target.engine === "dolphin" || ((await this.emissary?.()?.savesByContent()) ?? false);
    return [
      target.engine === "emissary"
        ? await fileStamp(emissaryExe ?? "")
        : await fileStamp(await installation.findDolphinExecutable()),
      // Only the settings a snapshot holds (snapshotSettings): not the launcher's [Online] ones, the chat window's place
      // or how the game draws.
      await settingsStamp("Dolphin.ini", path.join(config, "Dolphin.ini")),
      await settingsStamp("GFX.ini", path.join(config, "GFX.ini")),
      byContent ? await saveStamp(save) : await folderStamp(save),
    ];
  }

  /**
   * A hidden Dolphin (`-b --render`, Null video, unthrottled, no sound, no controllers) with a User folder of its own:
   * the player's settings and a copy of the NAND (the Brawl save), signed out (no Online/user.json: it never signs in
   * as the player). It boots `target`, keeps the snapshot at its menus and quits (core GameSwitchKept's maker,
   * BRAWL_ONLINE_SNAPSHOT_MAKER: the fingerprint names the player's save); the snapshot moves into the player's folder.
   */
  private async _makeDolphinSnapshot(target: SnapshotTarget, signal: AbortSignal): Promise<boolean> {
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    const exe = await installation.findDolphinExecutable();
    const nand = await installation.nandRoot();
    const user = path.join(this.netplayFolder(), "snapshot-maker", "User");
    await rm(user, { recursive: true, force: true });
    await mkdir(path.join(user, "Config"), { recursive: true });
    for (const name of ["Dolphin.ini", "GFX.ini", "Logger.ini"]) {
      await fs.promises
        .copyFile(path.join(installation.userFolder, "Config", name), path.join(user, "Config", name))
        .catch(() => undefined);
    }
    const settings = path.join(installation.userFolder, "GameSettings");
    if (existsSync(settings)) {
      await fs.promises.cp(settings, path.join(user, "GameSettings"), { recursive: true });
    }
    // The NAND without its big files (card images): the save and the system files Brawl reads.
    await fs.promises.cp(nand, path.join(user, "Wii"), {
      recursive: true,
      filter: (src) => {
        try {
          return fs.statSync(src).isDirectory() || fs.statSync(src).size < 64 * 1024 * 1024;
        } catch {
          return false;
        }
      },
    });
    const args = [
      ...buildNetplayDolphinArgs({
        userArgs: ["-u", user],
        sdCardImage: target.card,
        bootFile: target.boot,
        testMode: { active: false, harnessPort: null, dolphinExtraArgs: [] },
      }),
      "-b",
      "--render",
      "-v",
      "Null",
      ...[
        "Core.EmulationSpeed=0",
        "DSP.Backend=No Audio Output",
        "Core.WiiSDCardAllowWrites=False",
        "Core.SIDevice0=0",
        "Core.SIDevice1=0",
        "Core.SIDevice2=0",
        "Core.SIDevice3=0",
        "BluetoothPassthrough.Enabled=False",
        "General.UseDiscordPresence=False",
        `General.NANDRootPath=${path.join(user, "Wii")}`,
      ].flatMap((c) => ["-C", `Dolphin.${c}`]),
    ];
    const child = spawn(exe, args, {
      cwd: path.dirname(exe),
      env: { ...process.env, BRAWL_ONLINE_SNAPSHOT_MAKER: brawlSaveDir(nand) },
      stdio: "ignore",
      windowsHide: true,
    });
    trackMaker(child);
    try {
      if (child.pid) {
        os.setPriority(child.pid, os.constants.priority.PRIORITY_BELOW_NORMAL);
      }
    } catch {
      // (its normal priority, then)
    }
    const exited = await new Promise<boolean>((resolve) => {
      const done = (ok: boolean) => {
        clearTimeout(timer);
        signal.removeEventListener("abort", onAbort);
        resolve(ok);
      };
      const onAbort = () => {
        endMaker(child, (m) => log.warn(m));
        done(false);
      };
      const timer = setTimeout(() => {
        log.warn(`The game switch snapshot maker of ${target.name} took too long: ended`);
        endMaker(child, (m) => log.warn(m));
        done(false);
      }, SNAPSHOT_MAKER_TIMEOUT_MS);
      signal.addEventListener("abort", onAbort);
      child.once("exit", (code, sig) => {
        if (code !== 0 && !signal.aborted) {
          log.warn(`The game switch snapshot maker of ${target.name} quit with ${code ?? sig}`);
        }
        done(code === 0);
      });
      child.once("error", (err) => {
        log.warn(`The game switch snapshot maker of ${target.name} did not start: ${err.message}`);
        done(false);
      });
    });
    if (!exited || signal.aborted) {
      return false;
    }
    const made = path.join(user, "Online", "game-switch", "dolphin", snapshotKeyFile(target.key));
    const dest = path.join(installation.userFolder, "Online", "game-switch", "dolphin", snapshotKeyFile(target.key));
    if (!existsSync(`${made}.sav`) || !existsSync(`${made}.json`)) {
      log.warn(`The game switch snapshot maker of ${target.name} quit without keeping ${snapshotKeyFile(target.key)}`);
      return false;
    }
    await mkdir(path.dirname(dest), { recursive: true });
    // The notes last: a switch reads them first, then the snapshot they name.
    await rename(`${made}.sav`, `${dest}.sav`);
    await rename(`${made}.json`, `${dest}.json`);
    return true;
  }

  /**
   * A hidden EmissaryRecomp (docs/design/game-switch.md §4.7): the installed release linked into a folder of its own
   * (EmissaryRecomp.prepareForSnapshotMaker), its window never shown (AURORA_HIDDEN_WINDOW), muted, windowed, with
   * a copy of the player's Brawl save and a core User folder of its own (the player's Dolphin settings, no
   * Online/user.json: signed out). It boots `target`, keeps the snapshot at its menus and quits (core GameSwitchKept's
   * maker, BRAWL_ONLINE_SNAPSHOT_MAKER: the fingerprint names the player's save); the snapshot moves into the player's
   * folder. Ahead (SnapshotMakers) or while the player's EmissaryRecomp holds its card for it (_snapshotRequest).
   * Ahead it runs below normal priority, so it never slows the PC down; with the player `waiting` on it, at normal
   * priority (it then raises itself above normal, as the game does), so that whatever else keeps the PC busy does
   * not starve it. On staging (board card, 2026-12-09) a Cobalt switch waited 22 s for a 3.5 s maker run, 18 s of it
   * before the maker's first line, on a PC busy with other work.
   */
  private async _makeEmissarySnapshot(target: SnapshotTarget, signal: AbortSignal, waiting = false): Promise<boolean> {
    const emissary = this.emissary?.();
    if (!emissary) {
      return false;
    }
    const prepared = await emissary.prepareForSnapshotMaker();
    if ("why" in prepared) {
      log.info(`No EmissaryRecomp game switch snapshot of ${target.name}: ${prepared.why}`);
      return false;
    }
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    const nand = await installation.nandRoot();
    const core = path.join(this.netplayFolder(), "snapshot-maker", "EmissaryCore");
    await rm(core, { recursive: true, force: true });
    await mkdir(path.join(core, "Config"), { recursive: true });
    for (const name of ["Dolphin.ini", "GFX.ini", "Logger.ini"]) {
      await fs.promises
        .copyFile(path.join(installation.userFolder, "Config", name), path.join(core, "Config", name))
        .catch(() => undefined);
    }
    const userData = emissary.makerUserData;
    // The player's settings and shader caches, no texture packs (a boot unseen loads none).
    await seedPlaybackUserData(emissary.userData, userData);
    await unlinkShared(userData);
    const env = await prepareEmissaryLaunch(
      {
        userData,
        gameFolder: await emissary.gameRoot(),
        sdCardImage: target.card,
        netplaySave: netplaySaveStore(projectPlusStoreFolder(this.netplayFolder())),
        netplayNand: nand,
        onlineUserFolder: core,
        folder: target.folder,
        bootFile: target.boot || undefined,
      },
      (message) => log.info(`(snapshot maker) ${message}`),
    );
    // A copy of the player's save, never theirs (prepareEmissaryLaunch links it): the maker writes nothing of theirs.
    const makerNand = path.join(userData, "NAND");
    await unlinkBrawlSave(makerNand);
    if (existsSync(brawlSaveDir(nand))) {
      await removeTree(brawlSaveDir(makerNand));
      await fs.promises.cp(brawlSaveDir(nand), brawlSaveDir(makerNand), { recursive: true });
    }
    const configFile = path.join(userData, "Config.toml");
    let config = await fs.promises.readFile(configFile, "utf8").catch(() => "");
    config = setTomlValue(config, "video", "display_mode", tomlString("windowed"));
    config = setTomlValue(config, "video", "texture_replacements", "false");
    config = setTomlValue(config, "audio", "muted", "true");
    config = setTomlValue(config, "audio", "volume", "0.0");
    config = setTomlValue(config, "controller", "wii_remotes", "false");
    await writeFile(configFile, config);

    const exe = prepared.exe;
    log.info(`Making EmissaryRecomp's game switch snapshot of ${target.name} (${prepared.version}, hidden)`);
    emissary.setMakerRunning(true);
    try {
      const child = spawn(exe, [], {
        cwd: path.dirname(exe),
        env: {
          ...process.env,
          ...env,
          AURORA_HIDDEN_WINDOW: "1",
          BRAWL_ONLINE_SNAPSHOT_MAKER: brawlSaveDir(nand),
        },
        stdio: "ignore",
        windowsHide: true,
      });
      trackMaker(child);
      try {
        if (child.pid && !waiting) {
          os.setPriority(child.pid, os.constants.priority.PRIORITY_BELOW_NORMAL);
        }
      } catch {
        // (its normal priority, then)
      }
      const exited = await new Promise<boolean>((resolve) => {
        const done = (ok: boolean) => {
          clearTimeout(timer);
          signal.removeEventListener("abort", onAbort);
          resolve(ok);
        };
        const onAbort = () => {
          endMaker(child, (m) => log.warn(m));
          done(false);
        };
        const timer = setTimeout(() => {
          log.warn(`EmissaryRecomp's game switch snapshot maker of ${target.name} took too long: ended`);
          endMaker(child, (m) => log.warn(m));
          done(false);
        }, SNAPSHOT_MAKER_TIMEOUT_MS);
        if (signal.aborted) {
          onAbort();
          return;
        }
        signal.addEventListener("abort", onAbort);
        child.once("exit", () => done(true));
        child.once("error", () => done(false));
      });
      if (!exited || signal.aborted) {
        return false;
      }
    } finally {
      emissary.setMakerRunning(false);
    }
    const made = path.join(core, "Online", "game-switch", "emissary", snapshotKeyFile(target.key));
    const dest = path.join(installation.userFolder, "Online", "game-switch", "emissary", snapshotKeyFile(target.key));
    if (!existsSync(`${made}.sav`) || !existsSync(`${made}.json`)) {
      return false;
    }
    await mkdir(path.dirname(dest), { recursive: true });
    // The notes last: a switch reads them first, then the snapshot they name.
    await rename(`${made}.sav`, `${dest}.sav`);
    await rename(`${made}.json`, `${dest}.json`);
    return true;
  }

  async prepareSearchGames(
    ids: readonly string[],
    looks: Readonly<Record<string, SearchGameLook>> = {},
  ): Promise<string[]> {
    const games: { key: string; name: string; card: string; boot: string; art?: string; color?: string }[] = [];
    const dir = this.netplayOnlineDir();
    const artDir = path.join(dir, SEARCH_GAME_ART_FOLDER);
    for (const id of ids) {
      try {
        const game = await this._onlineGameSetup(id);
        if (game) {
          // Its banner on a game switch to it (docs/design/game-switch.md §4.8): its chip's picture and colour.
          const look = looks[id] ?? {};
          let art: string | null = null;
          if (look.art) {
            await mkdir(artDir, { recursive: true });
            art = await keepSearchGameArt(look.art, artDir, id).catch((err) => {
              log.warn(`${id}'s picture for the game switch could not be kept: ${err}`);
              return null;
            });
          }
          const color = look.color && /^#[0-9a-fA-F]{6}$/.test(look.color) ? look.color : undefined;
          games.push({
            key: game.key,
            name: game.name,
            card: game.card,
            boot: game.boot,
            ...(art ? { art } : {}),
            ...(color ? { color } : {}),
          });
        }
      } catch (err) {
        log.warn(`${id} is left out of the search: ${err instanceof Error ? err.message : String(err)}`);
      }
    }
    await mkdir(dir, { recursive: true });
    const file = path.join(dir, "search-games.json");
    const tmp = `${file}.tmp`;
    await writeFile(tmp, JSON.stringify({ version: 1, games, onlyThis: false }));
    await rename(tmp, file);
    log.info(`Search of ${games.map((g) => g.name).join(", ") || "this game only"}`);
    return games.map((g) => g.name);
  }

  private async _launchPlusFamilyDolphin(
    build: ModBuild,
    onClose?: () => void | Promise<void>,
  ): Promise<PlusFamilyLaunchResult> {
    if (this.netplayDolphinInstance && !(await this.closeNetplayIfIdle())) {
      throw new Error("Dolphin is already open with a game. Close it first.");
    }
    Preconditions.checkState(this.netplayDolphinInstance == null, "Dolphin is already open. Close it first.");
    this._assertNotMoving();
    this._assertNoBrawlbackMatch();
    if (build.missing) {
      throw new Error(`${build.name}'s files are missing.`);
    }
    await this.launchGate();
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    await this._repairBundledDolphin();
    const dolphinPath = await installation.findDolphinExecutable();
    await this._assertBrawlOnlineDolphin(DolphinLaunchType.NETPLAY);
    await installation.ensureUserFolder();
    await this._updateDolphinSettings(DolphinLaunchType.NETPLAY);
    // P+'s Netplay Launcher boots a P+Ex build (they ship P+'s own launcher files), the game's own
    // launcher a build with its own (REX): the key mm knows the build by is of that boot file.
    const pplusBoot = installation.netplayLauncherDol;
    // P+'s launcher files, which a P+Ex build boots from: a player who only plays mods has no Project+ install.
    if (!(await fileExists(pplusBoot))) {
      await this._ensureModBootFiles(installation);
    }
    const card = await identifyPlusFamilyCard(build, pplusBoot);
    if (!card || !build.sdPath) {
      log.warn(`Not starting ${build.name} for online play: its SD card is not a supported release`);
      return { status: "unsupported" };
    }
    if (!this.isDownloadedCard(build.sdPath)) {
      log.warn(`Not starting ${build.name} for online play: its SD card is one the player added (${build.sdPath})`);
      return { status: "unsupported" };
    }
    const bootFile = card.bootFile;
    const settings = plusFamilyGameSettings(card);
    if (settings) {
      const file = path.join(installation.userFolder, settings.file);
      await mkdir(path.dirname(file), { recursive: true });
      await writeFile(file, settings.text);
    }
    if (!(await fileExists(build.discPath))) {
      throw new Error(`Could not find the disc image: ${build.discPath}`);
    }
    const storeDir = projectPlusStoreFolder(this.netplayFolder());
    await ensureNetplaySave(storeDir, installation.userFolder);
    await this._ensureBrawlSave(installation, storeDir);
    await installation.setDefaultIso(build.discPath);
    const inUse = this.playbackDolphinInstances.size > 0;
    const sdCardImage = await this._preparePlusFamilySdCard(build.sdPath, card, DolphinLaunchType.NETPLAY, inUse);
    const testMode = readTestMode(process.env, app.isPackaged);
    // "Play Project+ with: EmissaryRecomp": the mod plays there too, on the same card, with its
    // folder's codeset and its boot file's name for its build. When the recomp can't play,
    // Dolphin does, as for Play.
    if (this.settingsManager.get().settings.playProjectPlusWith === "emissary") {
      const started = await this._launchEmissary(sdCardImage, testMode.active ? testMode.dolphinExtraArgs : [], {
        bootFile,
        folder: card.build.folder,
        name: card.build.name,
        catalogId: build.catalogId,
        plusFamily: card.build.id,
        onClose,
      });
      if ("status" in started) {
        if (started.status !== "started") {
          await Promise.resolve(onClose?.()).catch(() => undefined);
          throw new Error(`Could not start ${card.build.name} in Emissary (${started.status}).`);
        }
        log.info(`${card.build.name} (${card.key}) plays in EmissaryRecomp`);
        return { status: "started", id: card.build.id, name: card.build.name };
      }
      log.warn(`${card.build.name} plays with Dolphin, not EmissaryRecomp: ${JSON.stringify(started.fallback)}`);
    }
    const params = buildNetplayDolphinArgs({
      userArgs: installation.userArgs(),
      sdCardImage,
      bootFile,
      testMode,
    });
    log.info(`Launching dolphin for ${card.build.name} (${card.key}) at path: ${dolphinPath} ${params.join(" ")}`);
    const dolphinInstance = new DolphinInstance(dolphinPath, params);
    dolphinInstance.on("close", async (exitCode: number | null, signal: string | null) => {
      try {
        await this._updateLauncherSettings(DolphinLaunchType.NETPLAY);
      } catch (e) {
        log.error("Error encountered updating launcher settings.", e);
      }
      const onPurpose = this.netplayClosedOnPurpose === dolphinInstance;
      if (onPurpose) {
        this.netplayClosedOnPurpose = null;
      }
      this.netplayDolphinInstance = null;
      this.netplayOtherGame = null;
      this.netplayPlusFamily = null;
      this.netplayCatalogId = null;
      this.netplayStart = null;
      this.eventSubject.next({
        type: DolphinEventType.CLOSED,
        dolphinType: DolphinLaunchType.NETPLAY,
        exitCode: onPurpose ? 0 : exitCode,
      });
      // A room request the game never picked up must not act on the next start.
      void clearRoomRequest(this.netplayOnlineDir()).catch(() => undefined);
      log.warn(`Dolphin (${card.build.id}) exit code: ${exitCode?.toString(16)}, signal: ${signal}`);
      await Promise.resolve(onClose?.()).catch((err) => log.error(err));
      if (!onPurpose) {
        await this._keepCrashLog(installation, exitCode, signal);
      }
    });
    dolphinInstance.on("error", (err: Error) => {
      log.error(err);
    });
    try {
      await dolphinInstance.start();
    } catch (err) {
      await Promise.resolve(onClose?.()).catch((err2) => log.error(err2));
      if (err instanceof MacOsRosettaRequiredError) {
        this.eventSubject.next({
          type: DolphinEventType.ERROR,
          errorType: DolphinErrorType.ROSETTA_REQUIRED,
          dolphinType: DolphinLaunchType.NETPLAY,
        });
      }
      throw err;
    }
    this.netplayDolphinInstance = dolphinInstance;
    this.netplayOtherGame = card.build.name;
    this.netplayPlusFamily = card.build.id;
    this.netplayCatalogId = build.catalogId ?? null;
    return { status: "started", id: card.build.id, name: card.build.name };
  }

  /** `extraArgs` (netplay only): more arguments (`--controllers`); `onClose`: after it closed. */
  async configureDolphin(launchType: DolphinLaunchType, options: { extraArgs?: string[]; onClose?: () => void } = {}) {
    log.debug(`configuring ${launchType} dolphin...`);
    this._assertNotMoving();

    const installation = this.getInstallation(launchType);
    const dolphinPath = await installation.findDolphinExecutable();
    await installation.ensureUserFolder();
    await this._updateDolphinSettings(launchType);
    if (launchType === DolphinLaunchType.NETPLAY && !this.netplayDolphinInstance) {
      await this.launchGate();
      const instance = new DolphinInstance(dolphinPath, [...installation.userArgs(), ...(options.extraArgs ?? [])]);
      instance.on("close", async (exitCode: number | null, signal: string | null) => {
        try {
          await this._updateLauncherSettings(launchType);
        } catch (e) {
          log.error("Error encountered updating launcher settings.", e);
        }
        options.onClose?.();
        this.eventSubject.next({
          type: DolphinEventType.CLOSED,
          dolphinType: DolphinLaunchType.NETPLAY,
          exitCode,
        });
        this.netplayDolphinInstance = null;
        await this._keepCrashLog(installation, exitCode, signal);
      });
      instance.on("error", (err: Error) => {
        log.error(err);
        throw err;
      });
      await instance.start();
      this.netplayDolphinInstance = instance;
    } else if (launchType === DolphinLaunchType.PLAYBACK && this.playbackDolphinInstances.size === 0) {
      await this.launchGate();
      const instanceId = "configure";
      const instance = new PlaybackDolphinInstance(dolphinPath, installation.userArgs());
      instance.on("close", async (exitCode) => {
        this.eventSubject.next({
          type: DolphinEventType.CLOSED,
          dolphinType: DolphinLaunchType.PLAYBACK,
          instanceId,
          exitCode,
        });

        // Remove the instance from the map on close
        this.playbackDolphinInstances.delete(instanceId);
      });
      instance.on("error", (err: Error) => {
        log.error(err);
        throw err;
      });
      await instance.start();
      this.playbackDolphinInstances.set(instanceId, instance);
    }
  }

  /**
   * Slippi's "Reset Dolphin" re-downloads its build. Ours is not downloaded, so a
   * soft reset clears the cache and a hard reset also recreates the User folder
   * (the online `user.json` is rewritten on the next Play).
   */
  async reinstallDolphin(launchType: DolphinLaunchType, cleanInstall?: boolean) {
    switch (launchType) {
      case DolphinLaunchType.NETPLAY: {
        if (this.netplayDolphinInstance !== null) {
          log.warn("A netplay dolphin is open");
          return;
        }
        break;
      }
      case DolphinLaunchType.PLAYBACK: {
        if (this.playbackDolphinInstances.size > 0) {
          log.warn("A playback dolphin is open");
          return;
        }
        break;
      }
    }

    this._assertNotMoving();
    const installation = this.getInstallation(launchType);
    this._onStart(launchType);
    await installation.clearCache();
    if (cleanInstall) {
      await installation.resetUserFolder();
    }
    await this.installDolphin(launchType);
  }

  /**
   * Settings > Dolphin's game files folder: moves the netplay folder to the folder the player
   * picked (null: back to `<userData>/netplay`), see move_game_files.ts, with the Play button
   * showing the progress. A folder that already holds game files (a copy the player made) is used
   * as it is once the player agrees. The old files are deleted afterwards and the bundled Dolphin
   * is installed into the new folder.
   */
  async moveGameFiles(picked: string | null): Promise<GameFilesMoveResult> {
    if (this.movingGameFiles) {
      throw new GameFilesMoveError("The game files are already being moved.");
    }
    this.movingGameFiles = true;
    try {
      return await this._moveGameFiles(picked);
    } finally {
      this.movingGameFiles = false;
    }
  }

  private async _moveGameFiles(picked: string | null): Promise<GameFilesMoveResult> {
    this._assertCanMoveGameFiles();
    const from = this.netplayFolder();
    const defaultFolder = defaultNetplayFolder(app.getPath("userData"));
    const target: GameFilesTarget =
      picked == null
        ? await defaultGameFilesTarget(defaultFolder, from)
        : await chooseGameFilesTarget(picked, from, PRODUCT_NAME, this._launcherInstallFolder());
    if (target.kind === "adopt" && !(await confirmAdoptGameFiles(target.folder, from))) {
      return { action: "cancelled", folder: from, leftBehind: null };
    }
    // The bundled Dolphin's install must not write into the old folder while it is moved.
    await this.bundledDolphinReady();

    this._onStart(DolphinLaunchType.NETPLAY);
    try {
      await this._relocateGameFiles(from, target);
    } catch (err) {
      this._onComplete(DolphinLaunchType.NETPLAY, this._cachedVersion(DolphinLaunchType.NETPLAY));
      throw err;
    }
    const leftBehind = await this._finishGameFilesMove(from);
    return { action: target.kind === "move" ? "moved" : "adopted", folder: target.folder, leftBehind };
  }

  private _assertCanMoveGameFiles(): void {
    if (this.netplayDolphinInstance || this.playbackDolphinInstances.size > 0) {
      throw new GameFilesMoveError("Close Dolphin first.");
    }
    if (this.projectPlusInstall || this.modBootInstall) {
      throw new GameFilesMoveError("Wait for the Project+ download to finish first.");
    }
  }

  /**
   * Moves the game files from `from` into `target` (or takes the ones there) and points the
   * settings at them: the game files folder, and paths that were inside the old folder (Dolphin's
   * own replay folder is in its User folder). The old folder's files are still there.
   */
  private async _relocateGameFiles(from: string, target: GameFilesTarget): Promise<void> {
    if (target.kind === "move") {
      await moveGameFiles({
        from,
        to: target.folder,
        onProgress: (current, total) => this._onProgress(DolphinLaunchType.NETPLAY, current, total, "moveGameFiles"),
        log: (message) => log.info(message),
      });
    } else {
      log.info(`Using the game files already in ${target.folder}; deleting the ones in ${from}`);
    }
    const defaultFolder = defaultNetplayFolder(app.getPath("userData"));
    const isDefault = path.relative(target.folder, defaultFolder) === "";
    await this.settingsManager.updateSetting("gameFilesFolder", isDefault ? null : target.folder);
    await this._rebasePaths({ from, to: target.folder });

    // An executable set to the old folder is gone, and one set to the new folder is the default now.
    const settings = this.settingsManager.get().settings;
    const inMovedFolder = (p: string | null) =>
      p != null && [from, target.folder].some((dir) => isSubdirectory(dir, p));
    if (inMovedFolder(settings.netplayDolphinPath)) {
      await this.settingsManager.updateSetting("netplayDolphinPath", null);
    }
    if (inMovedFolder(settings.playbackDolphinPath)) {
      await this.settingsManager.updateSetting("playbackDolphinPath", null);
    }
  }

  /** Deletes the old game files and installs the bundled Dolphin into the new folder. The old folder when some files stayed. */
  private async _finishGameFilesMove(from: string): Promise<string | null> {
    let leftBehind: string | null = null;
    try {
      await removeGameFiles(from);
    } catch (err) {
      leftBehind = from;
      log.warn(`Could not delete the old game files in ${from}: ${err instanceof Error ? err.message : String(err)}`);
    }

    this.bundledInstall = null;
    for (const dolphinType of [DolphinLaunchType.NETPLAY, DolphinLaunchType.PLAYBACK]) {
      void this.installDolphin(dolphinType).catch((err) => log.error(err));
    }
    return leftBehind;
  }

  /** Points the settings and the replay database (setReplayPathRebaser) at `move.to` for what was in `move.from`. */
  private async _rebasePaths(move: FolderMove): Promise<void> {
    const updates = rebaseSettings(this.settingsManager.get().settings, [move]);
    if (updates.length > 0) {
      log.info(`Settings with paths in ${move.from} now point to ${move.to}: ${updates.map((u) => u.key).join(", ")}`);
      await this.settingsManager.updateSettings(updates);
    }
    await this.replayPathRebaser?.(move).catch((err) => {
      log.warn(`Could not update the replay database: ${err instanceof Error ? err.message : JSON.stringify(err)}`);
    });
  }

  /** The replay database's paths (replays/setup.ts): rows of files in a moved folder get its new path. */
  setReplayPathRebaser(rebase: (move: FolderMove) => Promise<void>): void {
    this.replayPathRebaser = rebase;
  }

  /**
   * Settings > Dolphin's Brawl Online folder (main_folder.ts): moves the game files into
   * `<folder>/Game Files` and the launcher's own replay folder (with its Highlights clips and
   * Spectated games; a replay folder the player chose stays) into `<folder>/Replays`, then
   * remembers the folder. Everything is checked before anything moves. When the replays fail to
   * move after the game files did, they stay where they were (`replaysError`).
   */
  async moveMainFolder(picked: string): Promise<MainFolderMoveResult> {
    if (this.movingGameFiles) {
      throw new GameFilesMoveError("The game files are already being moved.");
    }
    this.movingGameFiles = true;
    try {
      return await this._moveMainFolder(picked);
    } finally {
      this.movingGameFiles = false;
    }
  }

  private async _moveMainFolder(picked: string): Promise<MainFolderMoveResult> {
    this._assertCanMoveGameFiles();
    if (this.renderQueue?.jobs().some((job) => !["done", "error", "cancelled"].includes(job.state))) {
      throw new GameFilesMoveError("Wait for the videos being rendered to finish first.");
    }
    const settings = this.settingsManager.get().settings;
    const oldMainFolder = settings.mainFolder;
    const installFolder = this._launcherInstallFolder();
    const root = await chooseMainFolder(picked, PRODUCT_NAME);
    if (isInInstallFolder(root, installFolder)) {
      throw new GameFilesMoveError(
        `${root} is inside the launcher's install folder (${installFolder}), which every launcher ` +
          `update deletes. Choose a folder outside it.`,
      );
    }

    const gameFrom = this.netplayFolder();
    const gameTo = path.join(root, MAIN_FOLDER_GAME_FILES);
    let gameTarget: GameFilesTarget | null = null;
    if (!samePath(gameFrom, gameTo)) {
      gameTarget = await checkGameFilesTarget(gameTo, gameFrom, installFolder);
      if (!gameTarget) {
        throw new GameFilesMoveError(`${gameTo} already exists and is not empty.`);
      }
    }

    const replaysFrom = settings.rootSlpPath;
    const replaysTo = path.join(root, MAIN_FOLDER_REPLAYS);
    let replaysMove: FolderMove | null = null;
    if (
      isOwnReplayFolder(replaysFrom, defaultAppSettings.settings.rootSlpPath, oldMainFolder) &&
      !samePath(replaysFrom, replaysTo)
    ) {
      if (samePath(replaysFrom, root) || isSubdirectory(replaysFrom, root)) {
        throw new GameFilesMoveError(`Choose a folder outside ${replaysFrom}: your replays are there.`);
      }
      const there = await readdir(replaysTo).catch(() => [] as string[]);
      if (there.length > 0) {
        throw new GameFilesMoveError(`${replaysTo} already exists and is not empty.`);
      }
      replaysMove = { from: replaysFrom, to: replaysTo };
    }

    if (!gameTarget && !replaysMove) {
      if (oldMainFolder != null && samePath(oldMainFolder, root)) {
        throw new GameFilesMoveError(`Everything is already in ${root}.`);
      }
      await this.settingsManager.updateSetting("mainFolder", root);
      return { folder: root, gameFiles: "same", replays: "kept", replaysError: null, leftBehind: [] };
    }
    if (gameTarget?.kind === "adopt" && !(await confirmAdoptGameFiles(gameTarget.folder, gameFrom))) {
      return null;
    }
    log.info(
      `Moving to the Brawl Online folder ${root}: game files ${gameTarget ? `from ${gameFrom}` : "already there"}, ` +
        `replays ${replaysMove ? `from ${replaysFrom}` : `stay in ${replaysFrom}`}`,
    );
    // The bundled Dolphin's install must not write into the old folder while it is moved.
    await this.bundledDolphinReady();

    this._onStart(DolphinLaunchType.NETPLAY);
    if (gameTarget) {
      try {
        await this._relocateGameFiles(gameFrom, gameTarget);
      } catch (err) {
        this._onComplete(DolphinLaunchType.NETPLAY, this._cachedVersion(DolphinLaunchType.NETPLAY));
        throw err;
      }
    }

    const leftBehind: string[] = [];
    let replaysError: string | null = null;
    if (replaysMove) {
      try {
        const { copied } = await moveEntries({
          from: replaysMove.from,
          to: replaysMove.to,
          names: await readdir(replaysMove.from).catch(() => [] as string[]),
          onProgress: (current, total) => this._onProgress(DolphinLaunchType.NETPLAY, current, total, "moveGameFiles"),
          log: (message) => log.info(message),
        });
        // (The database first: the replay browser reads the new folder as soon as it is the setting.)
        await this._rebasePaths(replaysMove);
        await this.settingsManager.updateSetting("rootSlpPath", replaysMove.to);
        log.info(`Replays moved from ${replaysMove.from} to ${replaysMove.to}`);
        try {
          for (const name of copied) {
            await removeTree(path.join(replaysMove.from, name));
          }
          await rmdir(replaysMove.from).catch(() => undefined);
        } catch (err) {
          leftBehind.push(replaysMove.from);
          log.warn(`Could not delete the old replays in ${replaysMove.from}: ${err}`);
        }
      } catch (err) {
        replaysError = err instanceof Error ? err.message : String(err);
        log.warn(`The replays stay in ${replaysMove.from}: ${replaysError}`);
      }
    }

    if (gameTarget) {
      const left = await this._finishGameFilesMove(gameFrom);
      if (left) {
        leftBehind.push(left);
      }
    } else {
      this._onComplete(DolphinLaunchType.NETPLAY, this._cachedVersion(DolphinLaunchType.NETPLAY));
    }
    if (!gameTarget && replaysError) {
      throw new GameFilesMoveError(`The replays could not be moved: ${replaysError}`);
    }
    await this.settingsManager.updateSetting("mainFolder", root);
    // The old Brawl Online folder, if nothing is left in it.
    if (oldMainFolder != null && !samePath(oldMainFolder, root)) {
      await rmdir(oldMainFolder).catch(() => undefined);
    }
    return {
      folder: root,
      gameFiles: !gameTarget ? "same" : gameTarget.kind === "move" ? "moved" : "adopted",
      replays: !replaysMove ? "kept" : replaysError ? "failed" : "moved",
      replaysError,
      leftBehind,
    };
  }

  /** The folder every launcher update deletes or replaces (paths.ts launcherInstallFolder). */
  private _launcherInstallFolder(): string | null {
    return launcherInstallFolder({
      platform: process.platform,
      isPackaged: app.isPackaged,
      exePath: app.getPath("exe"),
    });
  }

  private _gameFilesInInstallFolder(): boolean {
    const folder = this.settingsManager.get().settings.gameFilesFolder;
    return folder != null && isInInstallFolder(folder, this._launcherInstallFolder());
  }

  /**
   * Game files moved into the launcher's install folder (before Settings refused it) are deleted
   * by every launcher update: the User folder with the player's Dolphin settings, hotkeys,
   * controller settings and custom textures, and the SD card (LUCA#19, bug report #42 and
   * 2026-10-19: the launcher in `D:\Emulation\...\Brawl Online`, the game files moved to its
   * `netplay` folder for the second SSD's space). At start-up they are moved next to the install
   * folder, on the same drive (`<parent>\Brawl Online Game Files`), else to `<userData>/netplay`
   * (or `<userData>/game-files` when that already has game files of its own). True if they were
   * moved; when no move works they stay where they are for this run.
   */
  private _moveGameFilesOutOfInstallFolder(): Promise<boolean> {
    if (!this.installFolderRescue) {
      this.installFolderRescue = (async () => {
        const installFolder = this._launcherInstallFolder();
        const userData = app.getPath("userData");
        const fallback = (await fileExists(path.join(defaultNetplayFolder(userData), "User")))
          ? path.join(userData, "game-files")
          : null;
        const targets: (string | null)[] = [
          ...(installFolder ? [path.join(path.dirname(installFolder), `${PRODUCT_NAME} Game Files`)] : []),
          fallback,
        ];
        for (const picked of targets) {
          log.warn(
            `The game files (${this.netplayFolder()}) are inside the launcher's install folder ` +
              `(${installFolder}), which every update deletes: moving them to ` +
              `${picked ?? defaultNetplayFolder(userData)}`,
          );
          try {
            const result = await this.moveGameFiles(picked);
            return result.action !== "cancelled";
          } catch (err) {
            log.error(`Could not move the game files out of the install folder: ${err}`);
          }
        }
        return false;
      })().finally(() => {
        this.installFolderRescue = null;
      });
    }
    return this.installFolderRescue;
  }

  private _assertNotMoving() {
    if (this.movingGameFiles) {
      throw new Error("The game files are being moved. Try again when the move is done.");
    }
  }

  /**
   * The netplay User folder, seeded from the development template the first time (2 GB, with the
   * Play button's progress). Start-up's theme extraction waits for the same seed.
   */
  ensureNetplayUserFolder(): Promise<void> {
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    let started = false;
    return installation.ensureUserFolder((current, total) => {
      if (!started) {
        started = true;
        this._onStart(DolphinLaunchType.NETPLAY);
      }
      this._onProgress(DolphinLaunchType.NETPLAY, current, total, "copyUserFolder");
    });
  }

  /** A step shown on the Play button from its first progress report until it ends (see runWithProgress). */
  private _withProgress<T>(
    dolphinType: DolphinLaunchType,
    phase: DolphinSetupPhase,
    step: (onProgress: (current: number, total: number) => void) => Promise<T>,
  ): Promise<T> {
    return runWithProgress(step, {
      start: () => this._onStart(dolphinType),
      progress: (current, total) => this._onProgress(dolphinType, current, total, phase),
      complete: () => this._onComplete(dolphinType, this._cachedVersion(dolphinType)),
    });
  }

  /** The version `--version` printed for this Dolphin, once it has (undefined before). */
  cachedDolphinVersion(dolphinType: DolphinLaunchType): string | undefined {
    return this._cachedVersion(dolphinType);
  }

  private _cachedVersion(dolphinType: DolphinLaunchType): string | undefined {
    return this.versionCache.get(this.getDolphinExecutablePath(dolphinType));
  }

  /**
   * Refuses a Dolphin Settings name that is not Brawl Online's (Project+'s own, Slippi's, a mod's):
   * it boots the game and our online menus, but never answers their requests, so nothing connects
   * (bug report #15; the card "Brawl Online accepts the P+ netplay build off the website without
   * errors"). The bundled build is ours, but a game does not start on one of another release than
   * the launcher (_otherReleaseBundledDolphin, bug report #448). A version `--version` could not
   * give is not judged.
   */
  private async _assertBrawlOnlineDolphin(
    dolphinType: DolphinLaunchType,
    { forGame = true }: { forGame?: boolean } = {},
  ): Promise<void> {
    const exePath = this.getDolphinExecutablePath(dolphinType);
    if (this.settingsManager.getDolphinPath(dolphinType) == null) {
      // The bundled build: the version the set-up's `--version` printed, once it has. Replays
      // still play on it (no server) and its settings open; online games cannot start.
      if (dolphinType !== DolphinLaunchType.NETPLAY || !forGame) {
        return;
      }
      const version = this.versionCache.get(exePath) ?? (await this.versionProbes.get(exePath));
      const stale = await this._otherReleaseBundledDolphin(version);
      if (stale) {
        throw new Error(stale);
      }
      return;
    }
    let version = this.versionCache.get(exePath);
    if (version == null) {
      version = await this.getInstallation(dolphinType).getDolphinVersion();
      if (version) {
        this.versionCache.set(exePath, version);
      }
    }
    if (version && !isBrawlOnlineDolphinVersion(version)) {
      log.warn(`Not starting ${exePath}: not Brawl Online's Dolphin (version: ${version})`);
      throw new Error(notBrawlOnlineDolphinMessage(exePath, version));
    }
    // Ours, but an old copy the server turns away (bug report #643). Replays and its settings still open.
    if (dolphinType === DolphinLaunchType.NETPLAY && forGame && isOlderReleaseDolphin(version, app.getVersion())) {
      log.warn(`Not starting ${exePath}: version ${version} is older than the launcher's ${app.getVersion()}`);
      throw new Error(olderReleaseDolphinMessage(exePath, version!, app.getVersion()));
    }
  }

  /**
   * Whether the installed bundled Dolphin (its `--version`) is another release than the launcher
   * (bug report #448: an update left the old Dolphin.exe beside the new dolphin.json): the reason
   * Play gives, else null. The install's dolphin.json goes, so the next start copies the bundle
   * again (once the player installed the launcher over it, the bundle is whole, but the copy has
   * the manifest of that version and may have the old executable's size).
   */
  private async _otherReleaseBundledDolphin(version: string | undefined): Promise<string | null> {
    const source = bundledDolphinSource({
      env: process.env,
      isPackaged: app.isPackaged,
      resourcesPath: process.resourcesPath,
    });
    // A bundle given by hand (PPO_BUNDLED_DOLPHIN) may be any version; development installs none,
    // and a Dolphin set in Settings > Dolphin is not the bundle's.
    if (
      !source ||
      !app.isPackaged ||
      process.env.PPO_BUNDLED_DOLPHIN?.trim() ||
      this.settingsManager.getDolphinPath(DolphinLaunchType.NETPLAY) != null
    ) {
      return null;
    }
    if (!version || !isOtherReleaseDolphin(version, app.getVersion())) {
      return null;
    }
    if (!this.otherReleaseLogged) {
      this.otherReleaseLogged = true;
      log.warn(
        `The installed Dolphin prints version ${version}, not the launcher's ${app.getVersion()}: ` +
          `the launcher's update left an old Dolphin in ${source}; installing it again on the next start`,
      );
    }
    await rm(path.join(this.netplayFolder(), DOLPHIN_MANIFEST_NAME), { force: true }).catch((err) =>
      log.warn(`Could not remove the installed Dolphin's ${DOLPHIN_MANIFEST_NAME}: ${err}`),
    );
    return otherReleaseDolphinMessage(source, version, app.getVersion());
  }

  /**
   * Installs the Dolphin build bundled with the launcher into `<userData>/netplay` when it is
   * missing or older (after a launcher update). Shared by the netplay and playback set-up, which
   * run at the same time on start-up. Progress is reported like Slippi's Dolphin download.
   */
  private _installBundledDolphin(): Promise<void> {
    const source = bundledDolphinSource({
      env: process.env,
      isPackaged: app.isPackaged,
      resourcesPath: process.resourcesPath,
    });
    if (!source) {
      // Development: the build next to the repository, nothing to install.
      this.bundledInstallDone = true;
      return Promise.resolve();
    }
    // A finished install whose executable has gone since (bug report #91: the disk filled up and
    // things were deleted) is done again, instead of Play failing until the launcher restarts.
    const exe = this.getDolphinExecutablePath(DolphinLaunchType.NETPLAY);
    if (this.bundledInstall && this.bundledInstallDone && !existsSync(exe)) {
      log.warn(`${exe} has gone since the bundled Dolphin was installed: installing it again`);
      this.bundledInstall = null;
    }
    if (!this.bundledInstall) {
      this.bundledInstallDone = false;
      let started = false;
      this.bundledInstall = installBundledDolphin({
        sourceDir: source,
        destDir: this.netplayFolder(),
        onProgress: (current, total) => {
          if (!started) {
            started = true;
            this._onStart(DolphinLaunchType.NETPLAY);
          }
          this._onProgress(DolphinLaunchType.NETPLAY, current, total, "installDolphin");
        },
        // Once per launcher update: kept in the warn-level main.log a bug report sends.
        log: (message) => log.warn(message),
        // A packaged launcher's own bundle carries its version; a bundle given by hand may not.
        launcherVersion: app.isPackaged && !process.env.PPO_BUNDLED_DOLPHIN?.trim() ? app.getVersion() : undefined,
      })
        .then(({ action, manifest }) => {
          log.info(`Bundled Dolphin ${manifest.version}: ${action}`);
          if (action === "installed") {
            // A new copy prints its own version (_otherReleaseBundledDolphin judges it).
            this.versionCache.delete(exe);
          }
          this.bundledInstallDone = true;
        })
        .catch((err) => {
          this.bundledInstall = null;
          throw err;
        });
    }
    return this.bundledInstall;
  }

  /**
   * Waits for the bundled Dolphin's install, starting it if it has not started. The theme
   * extraction runs DolphinTool from the install folder, and the install cannot replace a running
   * DolphinTool on Windows. Never throws: a failed install is reported by the Dolphin set-up.
   */
  async bundledDolphinReady(): Promise<void> {
    await this._installBundledDolphin().catch(() => undefined);
  }

  /**
   * Start-up's install of the bundled Dolphin removes the old build before it copies the new one,
   * so one that stopped half-way (a file in use) leaves no executable; a finished one can lose it
   * later. Play then installs it again, with the set-up progress, instead of failing until the
   * launcher restarts. An install that failed with the executable still there (a bundle short of
   * files, bug report #111) is tried again too, so Play shows its error rather than starting a
   * Dolphin that cannot start a match.
   */
  private async _repairBundledDolphin(): Promise<void> {
    if (this.bundledInstallDone && (await fileExists(this.getDolphinExecutablePath(DolphinLaunchType.NETPLAY)))) {
      return;
    }
    try {
      await this._installBundledDolphin();
    } finally {
      this._onComplete(DolphinLaunchType.NETPLAY, this._cachedVersion(DolphinLaunchType.NETPLAY));
    }
  }

  /**
   * Downloads P+'s files from P+'s official release (pinned, sha256-checked) into the netplay
   * User folder when they are missing, and puts the Brawl save template into the User folder
   * (`<User>/NetplaySave`). Nothing is downloaded when they are in place (also when a development User
   * template provided them and the Dolphin build has its own save template).
   */
  private _ensureProjectPlusFiles(installation: LocalDolphinInstallation): Promise<void> {
    if (!this.projectPlusInstall) {
      // Switched back to Project+ while a mod's share of its files came down: that finishes first (both write the
      // launcher files, the save template and the marker).
      const before = this.modBootInstall?.catch(() => undefined) ?? Promise.resolve();
      const storeDir = projectPlusStoreFolder(this.netplayFolder());
      const target: PPlusTarget = {
        userFolder: installation.userFolder,
        storeDir,
        downloadDir: path.join(storeDir, "downloads"),
        // The release before the update keeps its files for its replays: no download for them later.
        beforeCardUpdate: (card, paths, update) => this.pplusVersions().keepReplacedFiles(card, paths, update),
      };
      const release = this._pplusRelease();
      this.projectPlusInstall = (async () => {
        await before;
        let missing = await missingProjectPlusFiles(target, release);
        // A development build may carry its own template in Sys (Dolphin falls back to it).
        if (missing.includes(NETPLAY_SAVE_DIR) && existsSync(path.join(installation.sysFolder, NETPLAY_SAVE_DIR))) {
          missing = missing.filter((m) => m !== NETPLAY_SAVE_DIR);
        }
        if (missing.length > 0) {
          // The button changes with the first progress report (installDolphin ends it).
          let started = false;
          await installProjectPlusFiles({
            target,
            release,
            onProgress: ({ phase, current, total }) => {
              if (!started) {
                started = true;
                this._onStart(DolphinLaunchType.NETPLAY);
              }
              this._onProgress(DolphinLaunchType.NETPLAY, current, total, PPLUS_PHASES[phase]);
            },
            log: (message) => log.info(message),
          });
        }
        await ensureNetplaySave(storeDir, installation.userFolder);
        // Got again after the player removed it: start-up keeps it up to date again.
        await clearProjectPlusRemoved(storeDir);
      })().finally(() => {
        this.projectPlusInstall = null;
      });
    }
    return this.projectPlusInstall;
  }

  /** The player removed Project+ (removeProjectPlus) and nothing has played it since. */
  async projectPlusRemoved(): Promise<boolean> {
    return projectPlusRemoved(projectPlusStoreFolder(this.netplayFolder()));
  }

  /**
   * Settings > Mod Versions' Remove on Project+'s own release: deletes its SD card (`<User>/Wii/sd.raw`, what the game
   * wrote to it with it) and the copy Play boots (`pponline-sd`, and EmissaryRecomp's links to it). What the other
   * games need of its release stays (its launcher files, the Brawl save template), and so do the older releases kept
   * for replays (their own rows). The launcher's look keeps the card's part of it (projectPlusLook). Start-up then no
   * longer gets the card; anything that plays Project+ gets it again (_ensureProjectPlusFiles).
   */
  async removeProjectPlus(): Promise<void> {
    if (this.netplayDolphinInstance) {
      throw new Error(this.netplayOpenMessage());
    }
    this._assertNotMoving();
    await this.sdCardStarts.runExclusive(async () => {
      // A download of it running finishes first (its files would come back after).
      await this.projectPlusInstall?.catch(() => undefined);
      // Replays and spectated games on its card close (an older release's replay card is its own).
      for (const [id, instance] of [...this.playbackDolphinInstances.entries()]) {
        const release = this.playbackReleases.get(id) ?? null;
        if (release === null || release === this.pplusVersions().currentRelease) {
          await this._stopPlayback(id, instance);
        }
      }
      const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
      const card = installation.sdCardImage;
      const storeDir = projectPlusStoreFolder(this.netplayFolder());
      if (await fileExists(card)) {
        try {
          await this.projectPlusLook?.keep(card);
        } catch (err) {
          // The look then has Brawl's own parts where it had the card's: not a reason to keep 2 GB.
          log.warn(`Could not keep the launcher's look from ${card}: ${err instanceof Error ? err.message : err}`);
        }
      }
      await markProjectPlusRemoved(storeDir, this._pplusRelease().version);
      const copy = patchedSdCardFolder(this.netplayFolder());
      const cards = [card, path.join(copy, "sd.raw")];
      const ids = await Promise.all(cards.map((c) => fileId(c)));
      for (const link of this._emissaryCardLinks()) {
        const id = await fileId(link);
        if (id && ids.includes(id)) {
          await fs.promises.rm(link, { force: true });
          log.info(`Removed EmissaryRecomp's link to Project+'s card: ${link}`);
        }
      }
      await fs.promises.rm(copy, { recursive: true, force: true });
      await fs.promises.rm(card, { force: true });
      await forgetCardInPlace(card);
      log.info(`Removed Project+ ${this._pplusRelease().version}: ${card} and ${copy}`);
    });
    await this.projectPlusLook?.refresh().catch((err: unknown) => log.warn(err));
  }

  /** Mod Versions' Download on Project+ after it was removed: its files, as start-up gets them. */
  async getProjectPlus(): Promise<void> {
    this._assertNotMoving();
    await this.sdCardStarts.runExclusive(async () => {
      try {
        await this._ensureProjectPlusFiles(this.getInstallation(DolphinLaunchType.NETPLAY));
      } catch (err) {
        throw await asDiskSpaceError(err, this.netplayFolder(), "Project+'s game files");
      } finally {
        this._onComplete(DolphinLaunchType.NETPLAY, this._cachedVersion(DolphinLaunchType.NETPLAY));
      }
    });
  }

  /** EmissaryRecomp's SD card links (its play and playback User data): links of the card it last started on. */
  /**
   * Runs `remove` (Project Punch's Remove), then takes away EmissaryRecomp's links to `image`, the card it
   * deleted: a recomp that played it keeps it as `UserData/sd.raw` (a hard link), which would keep its bytes.
   */
  async removeCardWithEmissaryLinks(image: string, remove: () => Promise<void>): Promise<void> {
    const id = await fileId(image);
    await remove();
    for (const link of id ? this._emissaryCardLinks() : []) {
      if ((await fileId(link)) === id) {
        await fs.promises.rm(link, { force: true }).catch((err) => log.warn(`Could not remove ${link}: ${err}`));
        log.info(`Removed EmissaryRecomp's link to ${image}: ${link}`);
      }
    }
  }

  private _emissaryCardLinks(): string[] {
    const emissary = this.emissary?.();
    return emissary ? [emissary.userData, emissary.playbackUserData].map((dir) => path.join(dir, "sd.raw")) : [];
  }

  /** The client is switched to a mod of Project+ (Settings `onlineGame`, the logo's menu). */
  private _switchedToMod(): boolean {
    return onlineGame(this.settingsManager.get().settings.onlineGame).id !== PPLUS_ONLINE_GAME;
  }

  /**
   * Switched to a mod (docs/design/pplus-mods.md §8): of Project+'s release only what a mod needs, its launcher
   * files (Cobalt boots from P+'s Netplay Launcher) and the Brawl save template, about 17 MB read out of its zip
   * (pplus_boot_files.ts), not its 2 GB card. The mod itself comes from Other Games' catalog (the page asks).
   */
  private _ensureModBootFiles(installation: LocalDolphinInstallation): Promise<void> {
    if (!this.modBootInstall) {
      const storeDir = projectPlusStoreFolder(this.netplayFolder());
      const target: PPlusTarget = {
        userFolder: installation.userFolder,
        storeDir,
        downloadDir: path.join(storeDir, "downloads"),
      };
      const release = this._pplusRelease();
      this.modBootInstall = (async () => {
        if ((await missingProjectPlusBootFiles(target, release)).length > 0) {
          let started = false;
          await installProjectPlusBootFiles({
            target,
            release,
            onProgress: (current, total) => {
              if (!started) {
                started = true;
                this._onStart(DolphinLaunchType.NETPLAY);
              }
              this._onProgress(DolphinLaunchType.NETPLAY, current, total, "downloadGameFiles");
            },
            log: (message) => log.info(message),
          });
        }
        await ensureNetplaySave(storeDir, installation.userFolder);
      })().finally(() => {
        this.modBootInstall = null;
      });
    }
    return this.modBootInstall;
  }

  /** The Project+ release Play uses (a test may pin another). */
  private _pplusRelease(): PPlusRelease {
    return readTestMode(process.env, app.isPackaged).pplusRelease ?? PPLUS_RELEASE;
  }

  /** After a run that ended abnormally, keeps its log out of Dolphin's two-run rotation (crash_log.ts). */
  private async _keepCrashLog(
    installation: LocalDolphinInstallation,
    exitCode: number | null,
    signal: string | null,
  ): Promise<void> {
    if (!isAbnormalExit(exitCode, signal)) {
      return;
    }
    try {
      const kept = await keepCrashLog(path.join(installation.userFolder, "Logs"));
      if (kept) {
        log.warn(`Kept the crashed run's log as ${kept}`);
      }
    } catch (e) {
      log.error("Could not keep the crashed run's log.", e);
    }
  }

  /**
   * Seeds the NAND Play boots with P+'s Brawl save template when it has no Brawl save, so P+
   * never asks "Create save file for Project+?" (install/brawl_save.ts). An existing save is never
   * touched (but with `withUnlocks`, ensureBrawlSave's). A failure is logged and Play goes on: the
   * game then asks, as P+ does.
   */
  private async _ensureBrawlSave(
    installation: LocalDolphinInstallation,
    storeDir: string,
    { brokenOnly = false, withUnlocks = false }: { brokenOnly?: boolean; withUnlocks?: boolean } = {},
  ): Promise<void> {
    try {
      const result = await ensureBrawlSave({
        nandRoot: await installation.nandRoot(),
        templateRoots: [
          netplaySaveStore(storeDir),
          path.join(installation.userFolder, NETPLAY_SAVE_DIR),
          path.join(this.getInstallation(DolphinLaunchType.NETPLAY).userFolder, NETPLAY_SAVE_DIR),
          path.join(installation.sysFolder, NETPLAY_SAVE_DIR),
        ],
        brokenOnly,
        withUnlocks,
        log: (message) => log.info(message),
      });
      if (result.action !== "present" && result.backup) {
        const then = result.action === "seeded" ? "seeded P+'s template" : "no template to seed";
        log.warn(`Brawl save: moved one away from ${result.dir} to ${result.backup}; ${then}`);
      }
      if (result.action !== "present" && result.removed.length > 0) {
        log.warn(`Brawl save: replaced one without its banner in ${result.dir} (${result.removed.join(", ")})`);
      }
      if (result.action === "no-template") {
        log.warn(`Brawl save: no template for ${result.dir}`);
      } else if (result.action !== "seeded") {
        log.info(`Brawl save: ${result.action} (${result.dir})`);
      }
    } catch (err) {
      log.error(`Could not seed the Brawl save: ${err instanceof Error ? err.message : String(err)}`);
    }
  }

  /**
   * Right before a Dolphin starts: its NAND has a Brawl save, else it is seeded again (a playback
   * Dolphin on the user's prod, 2026-10-12, met P+'s "Create save file" prompt although the seed ran
   * earlier in the same launch). Logged as warnings, which a release's log keeps.
   */
  private async _checkBrawlSave(installation: LocalDolphinInstallation, storeDir: string): Promise<void> {
    const hasSave = async () => {
      const dir = brawlSaveDir(await installation.nandRoot());
      const files = await listBrawlSaveFiles(dir);
      return { dir, ok: files !== null && isUsableBrawlSave(files) };
    };
    const before = await hasSave();
    if (before.ok) {
      return;
    }
    log.warn(`No Brawl save in ${before.dir} before starting Dolphin (${installation.userFolder}); seeding it`);
    await this._ensureBrawlSave(installation, storeDir);
    const after = await hasSave();
    log.warn(`Brawl save in ${after.dir}: ${after.ok ? "seeded" : "still missing (P+ will ask to create one)"}`);
  }

  /**
   * Older Project+ releases for replays (pplus_versions.ts), in `<netplay>/pplus-versions`. The
   * launcher's own release is the pinned one (or the test mode's).
   */
  pplusVersions(): PPlusVersions {
    const root = path.join(this.netplayFolder(), "pplus-versions");
    const test = readTestMode(process.env, app.isPackaged);
    const currentRelease = (test.pplusRelease ?? PPLUS_RELEASE).version;
    if (!this.pplusVersionStore || this.pplusVersionStore.cardDir("") !== path.join(root, "cards")) {
      const url = test.active ? process.env.PPO_PPLUS_VERSIONS_URL?.trim() : undefined;
      this.pplusVersionStore = new PPlusVersions({
        root,
        currentRelease,
        baseUrl: url || undefined,
        log: (message) => log.info(message),
      });
    }
    return this.pplusVersionStore;
  }

  /** Closes a playback Dolphin and waits until it has gone (10 s at most). */
  private async _stopPlayback(id: string, instance: PlaybackDolphinInstance): Promise<void> {
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, 10_000);
      instance.once("close", () => {
        clearTimeout(timer);
        // (after the instance's own close handler, which removes it)
        setImmediate(resolve);
      });
      instance.stop();
    });
    this.playbackDolphinInstances.delete(id);
    this.playbackReleases.delete(id);
    this.renderSettings.delete(id);
    this.playbackEngines.delete(id);
  }

  /** The playback card of another Project+ release, with the plugin on it (made or checked). */
  private async _releaseCard(
    installation: LocalDolphinInstallation,
    release: string,
    onProgress?: (current: number, total: number) => void,
  ): Promise<string> {
    const env = this._pathEnv();
    const template = defaultUserTemplate(env);
    const plugin = await loadPlugin(defaultPluginLocation({ ...env, resourcesPath: process.resourcesPath }));
    const result = await this.pplusVersions().card(release, installation.sdCardImage, plugin, {
      protectedPaths: template ? [template] : [],
      onProgress,
    });
    log.info(`Project+ ${release} card for replays: ${result.image} (${result.action})`);
    return result.image;
  }

  /**
   * Every Project+ release Brawl Online knows and what of it is on this PC, the player's card's size, and the cards of
   * other releases put aside next to it. A card put aside on a release the store keeps gives that release its files
   * (once a run): its replays then need no download.
   */
  async pplusVersionStates(): Promise<{
    current: string;
    states: PPlusVersionState[];
    currentCardBytes: number;
    asideCards: { release: string; path: string; bytes: number }[];
  }> {
    const versions = this.pplusVersions();
    const installation = this.getInstallation(DolphinLaunchType.NETPLAY);
    const asideCards = await asideProjectPlusCards(installation.userFolder);
    let states = await versions.states();
    let took = false;
    for (const aside of asideCards) {
      const state = states.find((s) => s.release === aside.release);
      if (!state || state.current || state.filesReady || this.asideCardsRead.has(aside.path)) {
        continue;
      }
      this.asideCardsRead.add(aside.path);
      took = (await this._takeFilesFromAsideCard(aside.release, aside.path)) || took;
    }
    if (took) {
      states = await versions.states();
    }
    const size = (file: string) =>
      fs.promises.stat(file).then(
        (s) => s.size,
        () => 0,
      );
    // P+'s one card (the plugin written into it), which removeProjectPlus deletes.
    const currentCardBytes = await size(installation.sdCardImage);
    return { current: versions.currentRelease, states, currentCardBytes, asideCards };
  }

  /** Takes `release`'s files from a card of it put aside; whether any were found. Failures are only logged. */
  private async _takeFilesFromAsideCard(release: string, card: string): Promise<boolean> {
    const versions = this.pplusVersions();
    try {
      const { found, missing } = await versions.importFromCard(release, card);
      if (found > 0 && missing === 0) {
        await versions.noteKept(release, { reason: "import", at: new Date().toISOString() });
      }
      return found > 0;
    } catch (err) {
      log.warn(
        `Project+ ${release}'s files could not be read from ${card}: ${err instanceof Error ? err.message : err}`,
      );
      return false;
    }
  }

  /**
   * Gets `release` ready for replays: its files (from `importFrom`, a card or a Project+ folder of
   * that release on this PC, else downloaded), then its card. Progress through `onProgress`.
   */
  async preparePPlusRelease(
    release: string,
    {
      importFrom,
      onProgress,
      reason,
    }: { importFrom?: string; onProgress?: (p: PrepareProgress) => void; reason?: "replay" | "download" } = {},
  ): Promise<PPlusVersionState> {
    const versions = this.pplusVersions();
    const netplayInstallation = this.getInstallation(DolphinLaunchType.NETPLAY);
    // The player's card first: an older release is made from it.
    await this._ensureProjectPlusFiles(netplayInstallation);
    onProgress?.({ phase: "index", current: 0, total: 1 });
    await versions.index({ refresh: true });
    if (importFrom) {
      const card = await findProjectPlusCard(importFrom);
      if (!card) {
        throw new PPlusVersionError("damaged", `No Project+ SD card (sd.raw) was found in ${importFrom}.`);
      }
      const { missing } = await versions.importFromCard(release, card);
      if (missing > 0) {
        throw new PPlusVersionError(
          "card-unknown",
          `That card is not Project+ ${pplusReleaseLabel(release)}: ${missing} of its files are missing or different.`,
        );
      }
    } else {
      // A card of that release put aside here has its files: only what it lacks is downloaded.
      for (const aside of await asideProjectPlusCards(netplayInstallation.userFolder)) {
        if (aside.release === release) {
          await this._takeFilesFromAsideCard(release, aside.path);
        }
      }
      await versions.download(release, (current, total) => onProgress?.({ phase: "download", current, total }));
    }
    await versions.noteKept(release, {
      reason: importFrom ? "import" : reason ?? "replay",
      at: new Date().toISOString(),
    });
    // The card now (2 GB copied once), unless a playback Dolphin has it open.
    const running = [...this.playbackReleases.entries()].some(([, r]) => r === release);
    if (!running) {
      await this.sdCardStarts.runExclusive(() =>
        this._releaseCard(netplayInstallation, release, (current, total) =>
          onProgress?.({ phase: "card", current, total }),
        ),
      );
    }
    return versions.state(release);
  }

  /**
   * Finds a configured Brawl Mods entry whose SD card matches the supported mod `buildId`
   * (plus_family.ts). Used when playing or rendering replays recorded on a mod (Cobalt, P+Ex, REX).
   */
  private async _findPlusFamilyCard(buildId: string): Promise<{ mod: ModBuild; card: PlusFamilyCard } | null> {
    const target = plusFamilyBuild(buildId);
    const builds = this.modBuilds?.() ?? [];
    if (!target || !builds.length) {
      return null;
    }
    const pplusBoot = this.getInstallation(DolphinLaunchType.NETPLAY).netplayLauncherDol;
    for (const mod of builds) {
      if (mod.missing || !mod.sdPath || !(await fileExists(mod.sdPath))) {
        continue;
      }
      const card = await identifyPlusFamilyCard(mod, pplusBoot);
      if (card && card.build.id === buildId) {
        return { mod, card };
      }
    }
    // An older release of a catalog game, kept beside it for its replays: played as that game, on its own files.
    for (const kept of (await this.gameReleases?.().catch(() => [])) ?? []) {
      const game = builds.find((b) => b.catalogId === kept.id);
      if (!game || (target.catalogId && target.catalogId !== kept.id)) {
        continue;
      }
      const mod: ModBuild = {
        ...game,
        id: `${game.id}@${kept.release}`,
        catalogRelease: kept.release,
        launcherPath: kept.launcherPath,
        sdPath: kept.sdPath,
        hash: null,
        parts: null,
        hashKey: null,
      };
      const card = await identifyPlusFamilyCard(mod, pplusBoot);
      if (card && card.build.id === buildId) {
        return { mod, card };
      }
    }
    return null;
  }

  /**
   * Each downloaded game's card being made ready or checked now (by its path), and who shows its progress: one at a
   * time per card.
   */
  private readonly plusFamilySdCardJobs = new Map<
    string,
    { done: Promise<unknown>; watchers: Set<(current: number, total: number) => void> }
  >();

  /**
   * Runs `job` as the one job on `card` (`plusFamilySdCardJobs`), after the one running ends; `onProgress` sees the
   * running one's progress while it waits, then its own (`job`'s `report`).
   */
  private async _cardJob<T>(
    card: string,
    job: (report: (current: number, total: number) => void) => Promise<T>,
    onProgress?: (current: number, total: number) => void,
  ): Promise<T> {
    let running = this.plusFamilySdCardJobs.get(card);
    while (running) {
      if (onProgress) {
        running.watchers.add(onProgress);
      }
      await running.done.catch(() => undefined);
      if (onProgress) {
        running.watchers.delete(onProgress);
      }
      running = this.plusFamilySdCardJobs.get(card);
    }
    const watchers = new Set<(current: number, total: number) => void>(onProgress ? [onProgress] : []);
    const done = job((current, total) => watchers.forEach((watch) => watch(current, total)));
    const entry = { done, watchers };
    this.plusFamilySdCardJobs.set(card, entry);
    try {
      return await done;
    } finally {
      if (this.plusFamilySdCardJobs.get(card) === entry) {
        this.plusFamilySdCardJobs.delete(card);
      }
    }
  }

  /** The downloaded games' folder (`<netplay>/games`): the only cards online play uses, and writes into. */
  gamesFolder(): string {
    return path.join(this.netplayFolder(), GAMES_FOLDER);
  }

  /** Whether `sdPath` is a card of a game the launcher downloaded (its own, never a card the player added). */
  isDownloadedCard(sdPath: string | null | undefined): boolean {
    return !!sdPath && isInside(this.gamesFolder(), sdPath);
  }

  /**
   * Makes a downloaded mod's card ready to play online, in place (install/sd_card_in_place.ts: one card per game, no
   * copy): the plugin and the game's online files written into it. Shared by netplay and playback/render launches,
   * and the game switch snapshots made ahead, which pass `shown` false (not the Play button's "Preparing SD card").
   * A Play that comes while one runs waits for it, then checks the card itself.
   */
  private async _preparePlusFamilySdCard(
    sourceImage: string,
    card: PlusFamilyCard,
    launchType: DolphinLaunchType,
    inUse: boolean,
    shown = true,
  ): Promise<string> {
    const env = this._pathEnv();
    try {
      await this.cardMigration;
      if (!this.isDownloadedCard(sourceImage)) {
        throw new Error(`${sourceImage} is not a game the launcher downloaded`);
      }
      // The one plugin of every build.
      const plugin = await loadPlugin(defaultPluginLocation({ ...env, resourcesPath: process.resourcesPath }));
      const logInfo = (message: string) => log.info(message);
      // Add-ons built for data.cmnu on a card whose netplay menu has its lines elsewhere (Cobalt X): pointed at dnet.cmnu.
      // And a card whose waiting room stage has no files (Raturdays): the room plays on another stage.
      // And a mod's netplay random stage switch (Cobalt ships P+'s): the mod's own casual list on.
      // And a random stage variant whose file the card lacks (Cobalt X's Shadow Moses): a stand-in.
      // And a fighter whose moveset relocates a hitbox's number (REX's Master Chief): the entry off its table.
      // Made from the card's own files once per launcher, and kept beside the card (cardOnlineFiles).
      const makeFiles = async () => [
        ...(await netplayMenuFix(sourceImage, card.build.folder, logInfo)),
        ...(await roomStageFix(sourceImage, card.build.folder, logInfo)),
        ...(await netplayStageSwitchFix(sourceImage, card.build.folder, card.build.id, logInfo)),
        ...(await substageFix(sourceImage, card.build.folder, logInfo)),
        ...(await fighterRelocFix(sourceImage, card.build.folder, logInfo)),
      ];
      const filesKey = `${card.build.id}|${app.getVersion()}${app.isPackaged ? "" : `|dev ${process.pid}`}`;
      if (await this._gamesShared()) {
        return await this._copyPlusFamilySdCard(sourceImage, card, plugin, await makeFiles(), launchType, inUse, shown);
      }
      const step = (onProgress?: (current: number, total: number) => void) =>
        this._cardJob(
          sourceImage,
          async () => {
            const files = await cardOnlineFiles(sourceImage, filesKey, makeFiles, { inUse, log: logInfo });
            return prepareCardInPlace({
              image: sourceImage,
              files: [{ sdPath: plusFamilyPluginPath(card.build.folder), data: plugin.data }, ...files],
              inUse,
              log: logInfo,
            });
          },
          onProgress,
        );
      const result = shown ? await this._withProgress(launchType, "prepareSdCard", step) : await step();
      log.info(`Online plugin ${plugin.sha256.slice(0, 12)} on ${result.image} (${card.build.id}): ${result.action}`);
      return result.image;
    } catch (err) {
      log.error(err);
      if (err instanceof SdCardInUseError) {
        throw new Error("The game's SD card needs an update. Close the other Dolphin window, then try again.");
      }
      const code = (err as NodeJS.ErrnoException | undefined)?.code;
      if (code === "EBUSY" || code === "EPERM") {
        // Windows: another program still has the card open after prepareCardInPlace waited for it (bug report #670)
        throw new Error("Another Dolphin is using the game files. Close it, then try again.");
      }
      throw new Error(
        `Could not install the online game plugin on ${card.build.name}'s SD card: ${
          err instanceof Error ? err.message : String(err)
        }`,
      );
    }
  }

  /**
   * The games folder is a link to one every profile shares (tools/staging: each stage's launchers, with their own
   * plugins, play at once on one PC): its cards are never written, and each profile plays a copy of its own.
   */
  private async _gamesShared(): Promise<boolean> {
    return (await fs.promises.lstat(this.gamesFolder()).catch(() => null))?.isSymbolicLink() ?? false;
  }

  /** A shared games folder's card (`_gamesShared`): copied once with the plugin (`<netplay>/pponline-sd-<id>`). */
  private async _copyPlusFamilySdCard(
    sourceImage: string,
    card: PlusFamilyCard,
    plugin: PluginBinary,
    files: { sdPath: string; data: Buffer }[],
    launchType: DolphinLaunchType,
    inUse: boolean,
    shown: boolean,
  ): Promise<string> {
    const outputDir = path.join(this.netplayFolder(), `${MOD_CARD_COPY_PREFIX}${card.build.id}`);
    const template = defaultUserTemplate(this._pathEnv());
    const step = (onProgress?: (current: number, total: number) => void) =>
      this._cardJob(
        outputDir,
        (report) =>
          installPluginOnSdCard({
            sourceImage,
            outputDir,
            plugin,
            sdPath: plusFamilyPluginPath(card.build.folder),
            protectedPaths: template ? [template] : [],
            files,
            log: (message) => log.info(message),
            onProgress: report,
            inUse,
          }),
        onProgress,
      );
    const result = shown ? await this._withProgress(launchType, "prepareSdCard", step) : await step();
    log.info(
      `Online plugin ${plugin.sha256.slice(0, 12)} on ${result.image} (${card.build.id}, shared games): ${
        result.action
      }`,
    );
    return result.image;
  }

  /** A mod of P+'s netplay Code Menu fix for playing it alone (netplayMenuFix's activation): none for another game. */
  private async _offlineCodeMenuFix(build: ModBuild): Promise<CardFile[]> {
    if (!build.sdPath) {
      return [];
    }
    const boot = this.getInstallation(DolphinLaunchType.NETPLAY).netplayLauncherDol;
    const card = await identifyPlusFamilyCard(build, boot).catch(() => null);
    return card ? await netplayMenuFix(build.sdPath, card.build.folder, (message) => log.info(message), true) : [];
  }

  /**
   * A downloaded game's card as it came, before Other Games plays it (Play offline, a lobby): our plugin and online
   * files off it again (a few small files), but `files`. A card the player added is never written; nor one with
   * nothing of ours.
   */
  private async _plainDownloadedCard(sdPath: string | null | undefined, files: CardFile[] = []): Promise<void> {
    const pplusCard = this.getInstallation(DolphinLaunchType.NETPLAY).sdCardImage;
    const ours = this.isDownloadedCard(sdPath)
      ? !(await this._gamesShared())
      : path.resolve(sdPath ?? "") === path.resolve(pplusCard);
    if (!sdPath || !ours) {
      return;
    }
    await this.cardMigration;
    const state = await readInPlaceState(sdPath);
    if ((!state || state.written.length === 0) && files.length === 0) {
      return;
    }
    try {
      await this._cardJob(sdPath, () =>
        prepareCardInPlace({
          image: sdPath,
          files,
          prune: false,
          inUse: this.playbackDolphinInstances.size > 0,
          log: (message) => log.info(message),
        }),
      );
    } catch (err) {
      log.error(err);
      if (err instanceof SdCardInUseError) {
        throw new Error("The game's SD card needs an update. Close the other Dolphin window, then try again.");
      }
      throw err;
    }
  }

  /**
   * Resolves a replay header's target playback key: null for the launcher's own Project+ release,
   * `mod:<id>` when a configured Brawl Mods card matches the recorded mod, a Project+ release
   * string for older P+ releases, or `{ unplayableMod: name }` when the replay is from a mod
   * whose card isn't configured on this PC (`unplayableGame`: a listed mod's id).
   */
  private async _resolveReplayTarget(
    p: string,
    current: string,
    modCache: Map<string, boolean>,
  ): Promise<{ release: string | null; unplayableMod: string | null; unplayableGame?: string }> {
    const header = await readReplayHeader(p).catch(() => null);
    if (!header) {
      return { release: null, unplayableMod: null };
    }
    const play = replayPlaysOn(header.meta, current);
    if (!play.mod) {
      return { release: play.release, unplayableMod: null };
    }
    const build = replayModBuild(header.meta.gameBuild);
    if (build) {
      let hasCard = modCache.get(build.id);
      if (hasCard === undefined) {
        hasCard = (await this._findPlusFamilyCard(build.id)) != null;
        modCache.set(build.id, hasCard);
      }
      if (hasCard) {
        return { release: modReleaseKey(build.id), unplayableMod: null };
      }
    }
    return { release: play.release, unplayableMod: play.release, ...(build ? { unplayableGame: build.id } : {}) };
  }

  /**
   * Which Project+ release or supported mod replays play on (docs/design/pplus-versions.md,
   * docs/design/pplus-mods.md): their own when it is ready (`playing`, with the paths of the first
   * replay's release/mod: a request mixing builds plays those only), else what it needs first.
   * `current` plays older Project+ replays on the launcher's release anyway (`playAnyway`).
   */
  async decideReplayRelease(
    paths: string[],
    choice: ReplayPlayChoice,
  ): Promise<{ result: ReplayPlayResult; paths: string[]; release: string | null; playAnyway: boolean }> {
    const versions = this.pplusVersions();
    const current = versions.currentRelease;
    const modCache = new Map<string, boolean>();
    const targets = await Promise.all(paths.map((p) => this._resolveReplayTarget(p, current, modCache)));
    const releases = targets.map((t) => t.release);
    const first = releases[0] ?? null;
    const group = paths.filter((_, i) => releases[i] === first);
    const skippedAt = releases.findIndex((r) => r !== first);
    const skipped = paths.length - group.length;
    const skippedRelease = skippedAt >= 0 ? releases[skippedAt] ?? current : undefined;
    const playing = (release: string | null, playAnyway: boolean) => ({
      result: { status: "playing" as const, release, skipped, skippedRelease },
      paths: group,
      release,
      playAnyway,
    });
    if (first == null) {
      return playing(null, false);
    }
    if (targets[0]?.unplayableMod != null) {
      // A mod replay whose card isn't configured here (never played on Project+'s card).
      return {
        result: {
          status: "unplayable",
          release: targets[0].unplayableMod,
          current,
          mod: true,
          ...(targets[0].unplayableGame ? { game: targets[0].unplayableGame } : {}),
        },
        paths: group,
        release: null,
        playAnyway: false,
      };
    }
    if (modIdFromRelease(first) != null) {
      return playing(first, false);
    }
    if (choice === "current") {
      return playing(null, true);
    }
    if (!PLAYABLE_PPLUS_RELEASES.includes(first)) {
      return {
        result: { status: "unplayable", release: first, current },
        paths: group,
        release: null,
        playAnyway: false,
      };
    }
    await versions.index();
    const state = await versions.state(first);
    if (state.filesReady) {
      return playing(first, false);
    }
    return {
      result: { status: "needs-files", release: first, current, downloadBytes: state.downloadBytes },
      paths: group,
      release: null,
      playAnyway: false,
    };
  }

  /**
   * What rendering `paths` needs (render_queue.ts): each replay's Project+ release or supported mod
   * (null: the launcher's own P+ release, `mod:<id>`: a configured mod's card) once all of them are
   * here (`result` null); else, as for playing, the first release whose files are not here yet
   * (`needs-files`) or that this launcher cannot play (`unplayable`). `current`: older P+ replays
   * on the launcher's release, played anyway (mod replays still use their own card).
   */
  async decideRenderReleases(
    paths: string[],
    choice: ReplayPlayChoice,
  ): Promise<{
    result: Exclude<ReplayPlayResult, { status: "playing" }> | null;
    releases: (string | null)[];
    playAnyway: boolean;
  }> {
    const versions = this.pplusVersions();
    const current = versions.currentRelease;
    const modCache = new Map<string, boolean>();
    const targets = await Promise.all(paths.map((p) => this._resolveReplayTarget(p, current, modCache)));
    const releases = targets.map((t) => t.release);
    const missingMod = targets.find((t) => t.unplayableMod != null);
    if (missingMod?.unplayableMod != null) {
      return {
        result: {
          status: "unplayable",
          release: missingMod.unplayableMod,
          current,
          mod: true,
          ...(missingMod.unplayableGame ? { game: missingMod.unplayableGame } : {}),
        },
        releases,
        playAnyway: false,
      };
    }
    if (choice === "current") {
      const mapped = releases.map((r) => (modIdFromRelease(r) != null ? r : null));
      return {
        result: null,
        releases: mapped,
        playAnyway: releases.some((r) => r != null && modIdFromRelease(r) == null),
      };
    }
    const others = [...new Set(releases.filter((r): r is string => r != null && modIdFromRelease(r) == null))];
    for (const release of others) {
      if (!PLAYABLE_PPLUS_RELEASES.includes(release)) {
        return { result: { status: "unplayable", release, current }, releases, playAnyway: false };
      }
    }
    if (others.length) {
      await versions.index();
    }
    for (const release of others) {
      const state = await versions.state(release);
      if (!state.filesReady) {
        return {
          result: { status: "needs-files", release, current, downloadBytes: state.downloadBytes },
          releases,
          playAnyway: false,
        };
      }
    }
    return { result: null, releases, playAnyway: false };
  }

  /** Deletes an older release's files and card (closing a playback Dolphin that has it open). */
  async removePPlusRelease(release: string): Promise<void> {
    for (const [id, r] of [...this.playbackReleases.entries()]) {
      const instance = this.playbackDolphinInstances.get(id);
      if (r === release && instance) {
        await this._stopPlayback(id, instance);
      }
    }
    await this.pplusVersions().remove(release);
    // Its cards put aside go with it: one release, one row in Settings > Mod Versions.
    for (const aside of await asideProjectPlusCards(this.getInstallation(DolphinLaunchType.NETPLAY).userFolder)) {
      if (aside.release === release) {
        await fs.promises.rm(aside.path, { force: true });
        this.asideCardsRead.delete(aside.path);
        log.info(`Removed ${aside.path} with Project+ ${release}`);
      }
    }
  }

  /**
   * Writes our game plugin into P+'s one SD card (`<User>/Wii/sd.raw`, install/sd_card_in_place.ts: no copy) and
   * returns its path for Dolphin. The User template is never written. Without a card, nothing is installed unless
   * Play boots the game (`required`), which then fails. While another of our Dolphins runs (`inUse`), the card it
   * booted is shared as it is and never written.
   */
  private async _installOnlinePlugin(
    installation: LocalDolphinInstallation,
    required: boolean,
    inUse: boolean,
    onProgress?: (current: number, total: number) => void,
  ): Promise<string | null> {
    const sourceImage = installation.sdCardImage;
    if (!required && !(await fileExists(sourceImage))) {
      return null;
    }
    const env = this._pathEnv();
    const template = defaultUserTemplate(env);
    try {
      await this.cardMigration;
      const plugin = await loadPlugin(defaultPluginLocation({ ...env, resourcesPath: process.resourcesPath }));
      // P+'s one card, the plugin written into it (install/sd_card_in_place.ts; no copy). Never the template's.
      if (template) {
        await assertNotProtected(sourceImage, [template]);
      }
      onProgress?.(0, 1);
      const result = await this._cardJob(sourceImage, () =>
        prepareCardInPlace({
          image: sourceImage,
          files: [{ sdPath: PLUGIN_SD_PATH, data: plugin.data }],
          inUse,
          log: (message) => log.info(message),
        }),
      );
      onProgress?.(1, 1);
      log.info(`Online plugin ${plugin.sha256.slice(0, 12)} on ${result.image}: ${result.action}`);
      return result.image;
    } catch (err) {
      log.error(err);
      if (err instanceof SdCardInUseError) {
        // The launcher updated (a new plugin) or the P+ card changed while the other Dolphin ran.
        throw new Error("The game's SD card needs an update. Close the other Dolphin window, then try again.");
      }
      const code = (err as NodeJS.ErrnoException | undefined)?.code;
      if (code === "EBUSY" || code === "EPERM") {
        // Windows: a Dolphin started before a launcher update still has the card open
        throw new Error("Another Dolphin is using the game files. Close it, then try again.");
      }
      throw new Error(
        `Could not install the online game plugin on the Project+ SD card: ${
          err instanceof Error ? err.message : String(err)
        }`,
      );
    }
  }

  private async _getIsoPath(): Promise<string | undefined> {
    const isoPath = this.settingsManager.get().settings.isoPath ?? undefined;
    if (isoPath) {
      // Make sure the file actually exists
      if (!(await fileExists(isoPath))) {
        throw new Error(`Could not find the disc image: ${isoPath}`);
      }
    }
    return isoPath;
  }

  async importConfig(launchType: DolphinLaunchType, dolphinPath: string): Promise<void> {
    const installation = this.getInstallation(launchType);
    await installation.importConfig(dolphinPath);
    if (launchType === DolphinLaunchType.NETPLAY) {
      await this._updateLauncherSettings(launchType);
    }
  }

  private async _updateDolphinSettings(launchType: DolphinLaunchType) {
    const installation = this.getInstallation(launchType);
    await installation.updateSettings({
      replayPath: this.settingsManager.getRootSlpPath(),
      enableNetplayReplays: this.settingsManager.getEnableNetplayReplays(),
      enableMonthlySubfolders: this.settingsManager.getEnableMonthlySubfolders(),
      // As Dolphin plays it (Match Offline as its frames); _launchEmissary writes the recomp's when it plays instead.
      inputDelay: this.settingsManager.getGameInputDelay(false),
      // Only the games this PC plays: replays and spectated games are played by their recordings.
      offlineInputDelay:
        launchType === DolphinLaunchType.NETPLAY ? this.settingsManager.getOfflineDelayFrames(false) : 0,
      enableMusic: this.settingsManager.getEnableMusic(),
      disableChat: this.settingsManager.getDisableChat(),
      // Only the games this PC plays: replays, spectated games and clips draw the whole stage.
      potatoMode: launchType === DolphinLaunchType.NETPLAY && this.settingsManager.getPotatoMode(),
      disableScreenShake: this.settingsManager.getDisableScreenShake(),
      // Only the games this PC plays: it flashes this player's own fighter.
      redFlashLCancel: launchType === DolphinLaunchType.NETPLAY && this.settingsManager.getRedFlashLCancel(),
      enableStreamGames: this.settingsManager.getEnableStreamGames(),
      netplayNetwork: this.settingsManager.getNetplayNetwork(),
      pplusRelease: this.pplusVersions().currentRelease,
      inputDisplay: this.settingsManager.getInputDisplay(),
      showRank: this.settingsManager.get().settings.enableRankDisplay,
      clipHotkey: this.settingsManager.getClipHotkeyButtons(),
    });
    if (launchType === DolphinLaunchType.NETPLAY && !this.netplayDolphinInstance) {
      // A change the last Dolphin never took is in Dolphin.ini now.
      await clearInputDelayRequest(this.netplayOnlineDir());
    }
    if (launchType === DolphinLaunchType.NETPLAY) {
      await this.writeQuickChat();
    }
  }

  private async _updateLauncherSettings(launchType: DolphinLaunchType) {
    const installation = this.getInstallation(launchType);
    const newSettings = await installation.getSettings();

    await this._updateLauncherSetting(
      this.settingsManager.getRootSlpPath(),
      path.normalize(newSettings.replayPath),
      (val) => this.settingsManager.updateSetting("rootSlpPath", val),
    );
    await this._updateLauncherSetting(
      this.settingsManager.getEnableNetplayReplays(),
      newSettings.enableNetplayReplays,
      (val) => this.settingsManager.updateSetting("enableNetplayReplays", val),
    );
    await this._updateLauncherSetting(
      this.settingsManager.getEnableMonthlySubfolders(),
      newSettings.enableMonthlySubfolders,
      (val) => this.settingsManager.updateSetting("useMonthlySubfolders", val),
    );
    // Not Input Delay: only the launcher sets it, also while Dolphin runs, and a Dolphin that never
    // took the change (Configure, no game booted) saves its old value when it closes.
    await this._updateLauncherSetting(this.settingsManager.getEnableMusic(), newSettings.enableMusic, (val) =>
      this.settingsManager.updateSetting("enableMusic", val),
    );
    await this._updateLauncherSetting(this.settingsManager.getDisableChat(), newSettings.disableChat, (val) =>
      this.settingsManager.updateSetting("disableChat", val),
    );
    if (launchType === DolphinLaunchType.NETPLAY) {
      await this._updateLauncherSetting(this.settingsManager.getPotatoMode(), newSettings.potatoMode, (val) =>
        this.settingsManager.updateSetting("potatoMode", val),
      );
      await this._updateLauncherSetting(
        this.settingsManager.getDisableScreenShake(),
        newSettings.disableScreenShake,
        (val) => this.settingsManager.updateSetting("disableScreenShake", val),
      );
      await this._updateLauncherSetting(this.settingsManager.getRedFlashLCancel(), newSettings.redFlashLCancel, (val) =>
        this.settingsManager.updateSetting("redFlashLCancel", val),
      );
    }
    await this._updateLauncherSetting(
      this.settingsManager.getEnableStreamGames(),
      newSettings.enableStreamGames,
      (val) => this.settingsManager.updateSetting("enableStreamGames", val),
    );
  }

  private async _updateLauncherSetting<T>(currentVal: T, newVal: T, update: (val: T) => Promise<void>) {
    if (currentVal === newVal) {
      return;
    }
    await update(newVal);
  }

  private _onStart(dolphinType: DolphinLaunchType) {
    this.eventSubject.next({
      type: DolphinEventType.DOWNLOAD_START,
      dolphinType,
    });
  }

  /**
   * Sends progress, at most every PROGRESS_INTERVAL_MS per launch type; the start and end of a
   * step and a change of phase are always sent.
   */
  private _onProgress(dolphinType: DolphinLaunchType, current: number, total: number, phase?: DolphinSetupPhase) {
    if (!this.shouldSendProgress(dolphinType, current, total, phase)) {
      return;
    }
    this.eventSubject.next({
      type: DolphinEventType.DOWNLOAD_PROGRESS,
      dolphinType,
      progress: { current, total, phase },
    });
  }

  private _onComplete(dolphinType: DolphinLaunchType, dolphinVersion: string | undefined) {
    this.eventSubject.next({
      type: DolphinEventType.DOWNLOAD_COMPLETE,
      dolphinType,
      dolphinVersion,
    });
  }
}

export type GameFilesMoveResult = {
  action: "moved" | "adopted" | "cancelled";
  /** The netplay folder now in use. */
  folder: string;
  /** The old folder, when some of its files could not be deleted. */
  leftBehind: string | null;
};

/**
 * A Brawl Online folder move (null: cancelled). `gameFiles`: moved, the copy there taken, or
 * already there. `replays`: moved, kept (a folder the player chose, or already there) or failed
 * to move (`replaysError`: they stay where they were). `leftBehind`: old folders some of whose
 * files could not be deleted.
 */
export type MainFolderMoveResult = {
  folder: string;
  gameFiles: "moved" | "adopted" | "same";
  replays: "moved" | "kept" | "failed";
  replaysError: string | null;
  leftBehind: string[];
} | null;

/** Whether `file` is inside the folder `root` (not `root` itself). */
function isInside(root: string, file: string): boolean {
  const rel = path.relative(path.resolve(root), path.resolve(file));
  return rel !== "" && !rel.startsWith("..") && !path.isAbsolute(rel);
}

/** A file's identity on its drive (hard links of one file share it); null when there is no file. */
async function fileId(file: string): Promise<string | null> {
  const s = await fs.promises.stat(file, { bigint: true }).catch(() => null);
  return s && s.ino !== 0n ? `${s.dev}:${s.ino}` : null;
}

/** Moving back to `<userData>/netplay`: files left there (the launcher's own) are replaced. */
async function defaultGameFilesTarget(defaultFolder: string, current: string): Promise<GameFilesTarget> {
  if (path.relative(defaultFolder, current) === "") {
    throw new GameFilesMoveError(`The game files are already in ${defaultFolder}.`);
  }
  if (await fileExists(path.join(defaultFolder, "User"))) {
    return { folder: defaultFolder, kind: "adopt" };
  }
  await removeGameFiles(defaultFolder);
  return { folder: defaultFolder, kind: "move" };
}

async function confirmAdoptGameFiles(folder: string, current: string): Promise<boolean> {
  // On the launcher's window even when it is not focused, never a free-floating box over a game.
  const window = BrowserWindow.getFocusedWindow() ?? BrowserWindow.getAllWindows()[0];
  const options: MessageBoxOptions = {
    type: "question",
    buttons: ["Use these files", "Cancel"],
    defaultId: 0,
    cancelId: 1,
    message: `${folder} already has game files.`,
    detail: `Use them? The game files in ${current} are deleted.`,
  };
  const { response } = window ? await dialog.showMessageBox(window, options) : await dialog.showMessageBox(options);
  return response === 0;
}
