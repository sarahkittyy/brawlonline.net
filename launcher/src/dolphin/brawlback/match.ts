// One Brawlback match in Brawlback's Dolphin: the launch ticket, the process, and what it reports
// through the ticket's status file while it connects to the other player and starts the game
// (Brawlback's client: src-tauri/src/lib.rs launch_dolphin).

import type { ChildProcess } from "child_process";
import { spawn } from "child_process";
import fs from "fs";
import path from "path";

import { isAbnormalExit, keepCrashLog } from "../crash_log";
import type { CarryOptions } from "./controls";
import { carryOverControls } from "./controls";
import { readIniValue, setIniValues } from "./ini_text";
import type { BrawlbackFiles } from "./install";
import type {
  BrawlbackControllerType,
  DolphinStatus,
  LaunchTicket,
  MatchFound,
  TicketGame,
  TicketVideo,
} from "./protocol";
import { codesHashing, launchTicket, parseDolphinStatus, PPLUS_TICKET_GAME } from "./protocol";
import { ourGameGeometry, writeQtGeometry } from "./qt_geometry";

export { readIniValue, setIniValues } from "./ini_text";

/**
 * How a match's Dolphin ended. `failed`: it said why before the game started (`reason`: the other
 * player never arrived, a ticket it refused). `closed`: it exited after the game had started
 * (someone left, or its window was closed). `error`: it exited without starting and without a
 * reason, or with an error code. `stopped`: the launcher ended it.
 */
export type MatchEnd = {
  result: "closed" | "failed" | "error" | "stopped";
  /** The game had started. */
  started: boolean;
  reason: string;
  exitCode: number | null;
};

export type MatchRun = {
  ticket: LaunchTicket;
  /** Ends Dolphin (the launcher is quitting, or the match was cancelled). */
  stop(): void;
  done: Promise<MatchEnd>;
};

const STATUS_POLL_MS = 100;

const readText = (file: string) => fs.promises.readFile(file, "utf8").catch(() => "");

/**
 * Brawlback's Dolphin plays with the player's own controls (controls.ts: the controller they play
 * ours with as its port 1, with its mapping) and at the player's volume: read from the netplay
 * Dolphin's User folder and written into its own before each match. Returns the video settings the
 * ticket carries, read from the same place.
 */
export async function carryOverSettings(
  ourUser: string,
  theirUser: string,
  /** Settings written last, over everything else (tests and staging: no sound). */
  overrides: Record<string, Record<string, string>> = {},
  controls: {
    /** The controller kind the match was made with (the roster's), when known. */
    kind?: BrawlbackControllerType;
    log?: (message: string) => void;
  } & CarryOptions = {},
): Promise<TicketVideo> {
  const ourConfig = path.join(ourUser, "Config");
  const theirConfig = path.join(theirUser, "Config");
  const carriedControls = await carryOverControls(ourUser, theirUser, controls.kind, controls);
  controls.log?.(`Controls: ${carriedControls.summary}`);
  const ours = await readText(path.join(ourConfig, "Dolphin.ini"));
  const carried: Record<string, Record<string, string>> = {
    DSP: {},
    Interface: {},
    Analytics: {},
    ...carriedControls.ini,
  };
  const volume = readIniValue(ours, "DSP", "Volume");
  if (volume !== null) {
    carried.DSP.Volume = volume;
  }
  // Its window opens where our game's was, at its size, and its fullscreen on that screen
  // (qt_geometry.ts): the player's eyes stay where they were. Without it Brawlback's Dolphin picks
  // a screen itself, not always the game's.
  const geometry = ourGameGeometry(await readText(path.join(ourConfig, "Qt.ini")), ours);
  if (geometry !== null) {
    const theirQt = path.join(theirConfig, "Qt.ini");
    await fs.promises.writeFile(theirQt, writeQtGeometry(await readText(theirQt), "renderwidget", geometry));
  }
  // The game closes when its window does, without asking; and no questions at the first start.
  carried.Interface.ConfirmStop = "False";
  carried.Analytics.PermissionAsked = "True";
  for (const [section, values] of Object.entries(overrides)) {
    carried[section] = { ...carried[section], ...values };
  }
  const theirIni = path.join(theirConfig, "Dolphin.ini");
  await fs.promises.writeFile(theirIni, setIniValues(await readText(theirIni), carried));
  // Its fullscreen is a borderless window, never exclusive fullscreen. Their Dolphin switches
  // exclusive fullscreen on the UI thread (Gfx::SetFullscreen runs CheckForSwapChainChanges there,
  // from Alt+Enter and from every focus change while fullscreen) while the video thread keeps
  // presenting, and exits 0xC0000005 (bug reports #442, #490: Alt+Enter mid-match). Borderless,
  // the window's resize reaches the swap chain on the video thread only.
  const theirGfx = path.join(theirConfig, "GFX.ini");
  await fs.promises.writeFile(
    theirGfx,
    setIniValues(await readText(theirGfx), { Settings: { BorderlessFullscreen: "True" } }),
  );
  await keepMatchLog(theirUser);

  const backends: Record<string, TicketVideo["backend"]> = { D3D: "D3D", D3D12: "D3D12", Vulkan: "Vulkan", OGL: "OGL" };
  const fallback: TicketVideo["backend"] = process.platform === "win32" ? "D3D" : "Vulkan";
  const scale = Number(readIniValue(await readText(path.join(ourConfig, "GFX.ini")), "Settings", "InternalResolution"));
  return {
    backend: backends[readIniValue(ours, "Core", "GFXBackend") ?? ""] ?? fallback,
    internalResolution: Number.isInteger(scale) && scale >= 1 && scale <= 12 ? scale : 1,
    aspectRatio: 5,
    fullscreen: (readIniValue(ours, "Display", "Fullscreen") ?? "").toLowerCase() === "true",
  };
}

/**
 * The log categories Brawlback's Dolphin writes to User/Logs/dolphin.log in a match: the ticket,
 * its rendezvous and the game's start and end (bug report #427: a match that never connected left
 * no trace, their release ships with WriteToFile off). Info, not Debug: no per-frame lines. "CI" is
 * the controllers' ("Added device: SDL/0/..."): whether it found the device its port 1 names
 * (bug report #484).
 */
export const MATCH_LOG_CATEGORIES = ["NETPLAY", "CORE", "BOOT", "COMMON", "CI", "Brawlback", "Rollback", "GekkoNet"];

/** Turns on that log and keeps the last match's as dolphin.prev.log (the bug report sends both). */
async function keepMatchLog(theirUser: string): Promise<void> {
  const loggerIni = path.join(theirUser, "Config", "Logger.ini");
  await fs.promises.writeFile(
    loggerIni,
    setIniValues(await readText(loggerIni), {
      Options: { WriteToFile: "True", Verbosity: "4" },
      Logs: Object.fromEntries(MATCH_LOG_CATEGORIES.map((name) => [name, "True"])),
    }),
  );
  const logs = path.join(theirUser, "Logs");
  await fs.promises.mkdir(logs, { recursive: true });
  await fs.promises.rename(path.join(logs, "dolphin.log"), path.join(logs, "dolphin.prev.log")).catch(() => undefined);
}

/** The game a match plays: what its ticket names. */
export type MatchGame = {
  ticket: TicketGame;
  /** The launcher DOL Dolphin boots. */
  launcher: string;
  /** Its SD card image, "" without one. */
  card: string;
  /** Its Gecko codes file, "" without one. */
  geckoCodesFile: string;
  /** Its Wii NAND folder. */
  nand: string;
};

/** Project+, as the queue plays it. */
export async function pplusMatchGame(files: BrawlbackFiles): Promise<MatchGame> {
  const { geckoCodesFile } = await files.readGameConfig();
  return {
    ticket: PPLUS_TICKET_GAME,
    launcher: files.launcher,
    card: files.card,
    geckoCodesFile,
    nand: files.nand,
  };
}

/**
 * Starts Brawlback's Dolphin on `match`. Resolves once the process is running; `done` settles
 * when it has exited. `onStatus` gets each new state Dolphin reports.
 */
export async function runMatch(opts: {
  files: BrawlbackFiles;
  match: MatchFound;
  /** The game it plays (Project+ when not given). */
  game?: MatchGame;
  /** The Brawl disc image. */
  disc: string;
  video: TicketVideo;
  saveReplays: boolean;
  /** The launcher's Music setting (on when not given). */
  music?: boolean;
  /** Settings `brawlbackDelay` (their Dolphin's own when null or not given). */
  delay?: number | null;
  /** The installed Brawlback release (its tag): how its client fingerprints the codes file. */
  release?: string;
  /** Extra Dolphin arguments (tests: window place, sound off). */
  extraArgs?: readonly string[];
  onStatus?: (status: DolphinStatus) => void;
  log?: (message: string) => void;
  /** Test hook. */
  spawnProcess?: (program: string, args: string[], env: NodeJS.ProcessEnv) => ChildProcess;
}): Promise<MatchRun> {
  const { files, match } = opts;
  const log = opts.log ?? (() => undefined);
  const game = opts.game ?? (await pplusMatchGame(files));
  const geckoCodes = game.geckoCodesFile ? await fs.promises.readFile(game.geckoCodesFile) : null;
  for (const folder of [files.tickets, files.replays, game.nand]) {
    await fs.promises.mkdir(folder, { recursive: true });
  }
  // One-use files, named so that two matches (or two players on one PC) never share one.
  const name = `${match.match_id}-${match.player_id}-${process.pid}-${Date.now()}`.replace(/[^A-Za-z0-9._-]/g, "_");
  const ticketFile = path.join(files.tickets, `${name}.json`);
  const statusFile = path.join(files.tickets, `${name}.status.json`);
  const ticket = launchTicket({
    match,
    paths: {
      geckoCodes: game.geckoCodesFile,
      card: game.card,
      launcher: game.launcher,
      disc: opts.disc,
      nand: game.nand,
      status: statusFile,
      replays: files.replays,
    },
    video: opts.video,
    geckoCodes,
    codesHashing: codesHashing(opts.release),
    saveReplays: opts.saveReplays,
    music: opts.music,
    delay: opts.delay,
    game: game.ticket,
  });
  await fs.promises.rm(statusFile, { force: true });
  await fs.promises.writeFile(ticketFile, JSON.stringify(ticket), { mode: 0o600 });

  const args = ["--user", files.user, ...(opts.extraArgs ?? []), "--batch", "--brawlback-ticket", ticketFile];
  const env = { ...process.env, ...(process.platform === "linux" ? { APPIMAGE_EXTRACT_AND_RUN: "1" } : {}) };
  log(`Brawlback match ${match.match_id}: starting ${files.dolphin} as seat ${match.seat} of ${match.players.length}`);
  const child = opts.spawnProcess
    ? opts.spawnProcess(files.dolphin, args, env)
    : spawn(files.dolphin, args, { env, stdio: "ignore", windowsHide: false });

  let stopped = false;
  let last: DolphinStatus | null = null;
  const readStatus = async () => {
    const status = parseDolphinStatus(await readText(statusFile), match.match_id);
    if (status && status.sequence > (last?.sequence ?? 0)) {
      last = status;
      log(
        `Brawlback match ${match.match_id}: Dolphin says ${status.state}${status.reason ? ` (${status.reason})` : ""}`,
      );
      opts.onStatus?.(status);
    }
  };
  const poll = setInterval(() => void readStatus(), STATUS_POLL_MS);

  const done = new Promise<MatchEnd>((resolve) => {
    let settled = false;
    const finish = async (exitCode: number | null, failure: string | null, signal: string | null = null) => {
      if (settled) {
        return;
      }
      settled = true;
      clearInterval(poll);
      // A crash's log would be rotated away by the next two matches (bug report #490 lost the
      // first of its two crashes): kept as crash-<time>.log, which the bug report sends.
      if (!stopped && failure === null && isAbnormalExit(exitCode, signal)) {
        const kept = await keepCrashLog(path.join(files.user, "Logs")).catch(() => null);
        if (kept) {
          log(`Brawlback match ${match.match_id}: kept its log as ${kept}`);
        }
      }
      // Dolphin can write its last word and exit between two polls.
      await readStatus();
      await fs.promises.rm(ticketFile, { force: true }).catch(() => undefined);
      await fs.promises.rm(statusFile, { force: true }).catch(() => undefined);
      const status = last as DolphinStatus | null;
      const started = status?.state === "started" || status?.state === "stopped";
      let end: MatchEnd;
      if (stopped) {
        end = { result: "stopped", started, reason: "", exitCode };
      } else if (status?.state === "failed") {
        end = { result: "failed", started: false, reason: status.reason, exitCode };
      } else if (started) {
        end = { result: "closed", started: true, reason: status?.reason ?? "", exitCode };
      } else {
        end = {
          result: "error",
          started: false,
          reason: failure ?? "Dolphin closed before the game started",
          exitCode,
        };
      }
      log(`Brawlback match ${match.match_id}: ended ${end.result} (exit code ${exitCode ?? "none"}) ${end.reason}`);
      resolve(end);
    };
    child.once("error", (err) => void finish(null, err.message));
    child.once("exit", (code, signal) => void finish(code, null, signal));
  });

  return {
    ticket,
    stop: () => {
      stopped = true;
      child.kill();
    },
    done,
  };
}
