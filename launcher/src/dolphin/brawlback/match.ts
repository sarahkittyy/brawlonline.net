// One Brawlback match in Brawlback's Dolphin: the launch ticket, the process, and what it reports
// through the ticket's status file while it connects to the other player and starts the game
// (Brawlback's client: src-tauri/src/lib.rs launch_dolphin).

import type { ChildProcess } from "child_process";
import { spawn } from "child_process";
import fs from "fs";
import path from "path";

import type { BrawlbackFiles } from "./install";
import type { DolphinStatus, LaunchTicket, MatchFound, TicketGame, TicketVideo } from "./protocol";
import { launchTicket, parseDolphinStatus, PPLUS_TICKET_GAME } from "./protocol";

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

/** The `[Section] Key = value` lines of an ini, changed or added in place; everything else is kept. */
export function setIniValues(contents: string, values: Record<string, Record<string, string>>): string {
  const newline = contents.includes("\r\n") ? "\r\n" : "\n";
  const lines = contents.length > 0 ? contents.split(/\r?\n/) : [];
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  for (const [section, keys] of Object.entries(values)) {
    const header = `[${section}]`;
    let start = lines.findIndex((line) => line.trim().toLowerCase() === header.toLowerCase());
    if (start < 0) {
      if (lines.length > 0 && lines[lines.length - 1].trim() !== "") {
        lines.push("");
      }
      lines.push(header);
      start = lines.length - 1;
    }
    for (const [key, value] of Object.entries(keys)) {
      let end = lines.findIndex((line, index) => index > start && /^\s*\[.*\]\s*$/.test(line));
      if (end < 0) {
        end = lines.length;
      }
      const at = lines.findIndex(
        (line, index) =>
          index > start &&
          index < end &&
          line.split("=")[0].trim().toLowerCase() === key.toLowerCase() &&
          line.includes("="),
      );
      if (at >= 0) {
        lines[at] = `${key} = ${value}`;
      } else {
        lines.splice(end, 0, `${key} = ${value}`);
      }
    }
  }
  return lines.join(newline) + newline;
}

/** One `[Section] Key` of an ini, or null. */
export function readIniValue(contents: string, section: string, key: string): string | null {
  let inSection = false;
  for (const line of contents.split(/\r?\n/)) {
    const header = /^\s*\[(.*)\]\s*$/.exec(line);
    if (header) {
      inSection = header[1].toLowerCase() === section.toLowerCase();
    } else if (inSection) {
      const at = line.indexOf("=");
      if (at > 0 && line.slice(0, at).trim().toLowerCase() === key.toLowerCase()) {
        return line.slice(at + 1).trim();
      }
    }
  }
  return null;
}

const readText = (file: string) => fs.promises.readFile(file, "utf8").catch(() => "");

/**
 * Brawlback's Dolphin plays with the player's own controls: the controller profiles and the
 * ports' devices of the netplay Dolphin's User folder are copied into its User folder before each
 * match. Returns the video settings the ticket carries, read from the same place.
 */
export async function carryOverSettings(
  ourUser: string,
  theirUser: string,
  /** Settings written last, over everything else (tests and staging: no sound). */
  overrides: Record<string, Record<string, string>> = {},
): Promise<TicketVideo> {
  const ourConfig = path.join(ourUser, "Config");
  const theirConfig = path.join(theirUser, "Config");
  await fs.promises.mkdir(theirConfig, { recursive: true });
  for (const name of ["GCPadNew.ini", "WiimoteNew.ini"]) {
    await fs.promises.copyFile(path.join(ourConfig, name), path.join(theirConfig, name)).catch(() => undefined);
  }
  const ours = await readText(path.join(ourConfig, "Dolphin.ini"));
  const carried: Record<string, Record<string, string>> = { Core: {}, DSP: {}, Interface: {}, Analytics: {} };
  for (const key of [
    "SIDevice0",
    "SIDevice1",
    "SIDevice2",
    "SIDevice3",
    "AdapterRumble0",
    "AdapterRumble1",
    "AdapterRumble2",
    "AdapterRumble3",
  ]) {
    const value = readIniValue(ours, "Core", key);
    if (value !== null) {
      carried.Core[key] = value;
    }
  }
  const volume = readIniValue(ours, "DSP", "Volume");
  if (volume !== null) {
    carried.DSP.Volume = volume;
  }
  // The game closes when its window does, without asking; and no questions at the first start.
  carried.Interface.ConfirmStop = "False";
  carried.Analytics.PermissionAsked = "True";
  for (const [section, values] of Object.entries(overrides)) {
    carried[section] = { ...carried[section], ...values };
  }
  const theirIni = path.join(theirConfig, "Dolphin.ini");
  await fs.promises.writeFile(theirIni, setIniValues(await readText(theirIni), carried));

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
    saveReplays: opts.saveReplays,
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
    const finish = async (exitCode: number | null, failure: string | null) => {
      if (settled) {
        return;
      }
      settled = true;
      clearInterval(poll);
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
    child.once("exit", (code) => void finish(code, null));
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
