// Snapshots made ahead (docs/design/game-switch.md §4.4). A search of several games switches the running game to the
// one its match is in from a snapshot of that game; the game itself keeps one of each game it ran, at its menus. The
// launcher makes the others in the background so the first match in a game is a switch too: while no game runs, for
// each installed engine (Dolphin always, EmissaryRecomp once it is installed) and each installed game that plays
// online, a hidden engine of its own boots the game, signed out, keeps the snapshot at its menus and quits, and the
// snapshot goes into the player's folder. One at a time, at low priority; any launch stops it at once.
//
// A snapshot is made again when what went into it changes: the engine, the game's card or boot file, the Brawl save
// (rules, names: a snapshot holds the save of its boot) or the engine's settings. The engine checks its own
// fingerprint before a switch (core GameSwitchKept); this record only says when the launcher should make one.

import { createHash } from "crypto";
import fs from "fs";
import path from "path";

/** A maker that failed waits this long before the same snapshot is tried again. */
const RETRY_AFTER_FAILURE_MS = 60 * 60 * 1000;

/**
 * Makers start only once no game has run for this long: never one after the other as a game closes (bug report #538
 * and Discord, 2026-12-09: players saw Dolphin start and quit again and again once they left a game).
 */
export const SNAPSHOT_IDLE_MS = 2 * 60 * 1000;

/**
 * A snapshot is made at most this often, whatever changed (a failed one too): whatever keeps changing what goes into
 * it, its maker does not run again and again.
 */
export const SNAPSHOT_REMAKE_MS = 10 * 60 * 1000;

/** A maker that has not kept its snapshot by then is ended. */
export const SNAPSHOT_MAKER_TIMEOUT_MS = 120_000;

/** A snapshot's file name for build `key`, as core GameSwitchKept::Path makes it (letters, digits, + and - kept). */
export function snapshotKeyFile(key: string): string {
  return key.replace(/[^A-Za-z0-9+-]/g, "_");
}

export type SnapshotEngine = "dolphin" | "emissary";

export type SnapshotTarget = {
  engine: SnapshotEngine;
  key: string;
  name: string;
  card: string;
  boot: string;
  /** A mod of Project+'s folder on its card (EmissaryRecomp installs that folder's codes); none: Project+'s. */
  folder?: string;
};

export type SnapshotMakersOptions = {
  /** A game, a replay, a render or an install runs (or is about to): no maker then. */
  busy: () => boolean;
  /** What should have a snapshot now (prepares the games' cards as Play would). */
  targets: () => Promise<SnapshotTarget[]>;
  /** What went into a snapshot of `target`, beyond its card and boot (the engine, its settings, the save). */
  inputs: (target: SnapshotTarget) => Promise<string[]>;
  /** Where the player's engine keeps `target`'s snapshot (its .sav; the .json beside it). */
  snapshotPath: (target: SnapshotTarget) => string;
  /** Runs the hidden maker of `target`; resolves true once its snapshot is in the player's folder. */
  make: (target: SnapshotTarget, signal: AbortSignal) => Promise<boolean>;
  /** The record of what each snapshot was made from. */
  recordFile: () => string;
  log: (message: string) => void;
  /** How often to look (ms). */
  intervalMs?: number;
  /** How long no game must have run before a maker starts (ms; SNAPSHOT_IDLE_MS). */
  idleMs?: number;
  /** The clock (tests). */
  now?: () => number;
};

/** A file's size and time, or "none": a change of either makes a new snapshot. */
export async function fileStamp(file: string): Promise<string> {
  try {
    const s = await fs.promises.stat(file);
    return `${s.size}@${Math.round(s.mtimeMs)}`;
  } catch {
    return "none";
  }
}

/** The newest change in a folder (the Brawl save): a snapshot holds the save of its boot. */
export async function folderStamp(dir: string): Promise<string> {
  let newest = 0;
  try {
    for (const name of await fs.promises.readdir(dir)) {
      const s = await fs.promises.stat(path.join(dir, name)).catch(() => null);
      if (s) {
        newest = Math.max(newest, s.mtimeMs);
      }
    }
  } catch {
    return "none";
  }
  return String(Math.round(newest));
}

/**
 * The settings of Dolphin.ini and GFX.ini no snapshot holds, by section ("*": the whole section). A snapshot is the
 * emulated machine at the game's menus: the engine's own settings that shape it (MMU, CPU core, DSP HLE or LLE, EFB
 * and XFB copies to RAM) count, what only draws, sounds or is the launcher's own does not, nor what the maker sets
 * itself (Null video, no sound, no controllers, the card read-only, its own NAND). Until bug report #629 (2026-12-12,
 * launcher 0.2.45) both files counted whole: the chat window's place, the input delay after an online game on
 * Automatic, a graphics setting, any setting in [Online] made every snapshot again, up to ten hidden engines in a row.
 * [Online] Music counts: with music off the game's music share is set to 0 in its memory (GameBridge ApplyMusicOff,
 * the "[P+] Music Off" patch), so a snapshot made then would switch to a game with no music once it is on again.
 */
const SETTINGS_NO_SNAPSHOT_HOLDS: Record<string, Record<string, readonly (string | RegExp)[] | "*">> = {
  "Dolphin.ini": {
    General: ["ISOPaths", "RecursiveISOPaths", "UseDiscordPresence", "NANDRootPath", /^ISOPath\d+$/],
    Core: ["GFXBackend", "EmulationSpeed", "WiiSDCardAllowWrites", /^SIDevice\d$/],
    DSP: ["Backend", "Volume"],
    Online: "*",
    Analytics: "*",
    Interface: "*",
    Display: "*",
    NetPlay: "*",
    SDL_Hints: "*",
    BluetoothPassthrough: "*",
    USBPassthrough: "*",
    AutoUpdate: "*",
    GameList: "*",
  },
  "GFX.ini": { Settings: "*", Enhancements: "*", Hardware: "*", Stereoscopy: "*" },
};

/** The [Online] settings a snapshot holds (SETTINGS_NO_SNAPSHOT_HOLDS). */
const ONLINE_SETTINGS_A_SNAPSHOT_HOLDS: readonly string[] = ["Music"];

/**
 * The settings of an engine's Dolphin.ini or GFX.ini (`name`, `text`) that go into a snapshot, one `[Section] key =
 * value` line each, sorted: the same settings in another order, or a comment, make no new snapshot.
 */
export function snapshotSettings(name: "Dolphin.ini" | "GFX.ini", text: string): string {
  const skip = SETTINGS_NO_SNAPSHOT_HOLDS[name];
  const lines: string[] = [];
  let section = "";
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#") || line.startsWith(";")) {
      continue;
    }
    const header = /^\[(.*)\]$/.exec(line);
    if (header) {
      section = header[1];
      continue;
    }
    const eq = line.indexOf("=");
    const key = (eq < 0 ? line : line.slice(0, eq)).trim();
    const value = eq < 0 ? "" : line.slice(eq + 1).trim();
    const skipped = skip[section];
    const held =
      name === "Dolphin.ini" && section === "Online"
        ? ONLINE_SETTINGS_A_SNAPSHOT_HOLDS.includes(key)
        : skipped !== "*" && !(skipped ?? []).some((k) => (typeof k === "string" ? k === key : k.test(key)));
    if (held) {
      lines.push(`[${section}] ${key} = ${value}`);
    }
  }
  return lines.sort().join("\n");
}

/** `snapshotSettings` of the file `file`, hashed ("none" without it). */
export async function settingsStamp(name: "Dolphin.ini" | "GFX.ini", file: string): Promise<string> {
  try {
    return createHash("sha256")
      .update(snapshotSettings(name, await fs.promises.readFile(file, "utf8")))
      .digest("hex")
      .slice(0, 16);
  } catch {
    return "none";
  }
}

/**
 * What of the Brawl save in `dir` a snapshot holds, as the core reckons it (GameSwitchKept SaveStamp, which the
 * engine checks before a switch): autosv0/1.bin by their bytes without those every session changes (the record's
 * counters, the play time, the online games' rules, the padding before the checksum (zeros from Dolphin, 0xCC from
 * EmissaryRecomp) and the checksum), the other files by size and time. A session's
 * save makes no snapshot stale; a new name tag, a control or an option does. Until 2026-12-09 the save's newest time
 * counted, and nearly every game made every snapshot again once it closed.
 */
export const SAVE_SESSION_BYTES: readonly (readonly [number, number])[] = [
  [0x2a0, 0x320],
  [0x7f0, 0x810],
  [0x81c, 0x82c],
  [0xc660, Infinity],
];

export async function saveStamp(dir: string): Promise<string> {
  let names: string[];
  try {
    names = (await fs.promises.readdir(dir)).sort();
  } catch {
    return "none";
  }
  const hash = createHash("sha256");
  for (const name of names) {
    hash.update(`${name}/`);
    const file = path.join(dir, name);
    if (name === "autosv0.bin" || name === "autosv1.bin") {
      const bytes = await fs.promises.readFile(file).catch(() => Buffer.from("unread"));
      for (const [from, to] of SAVE_SESSION_BYTES) {
        bytes.fill(0, Math.min(from, bytes.length), Math.min(to, bytes.length));
      }
      hash.update(bytes);
    } else {
      hash.update(await fileStamp(file));
    }
  }
  return hash.digest("hex").slice(0, 16);
}

/**
 * The order the makers go in: the games of the last search of several games first (a match there switches to one of
 * them), and among those as among the rest the engine Play plays with first; otherwise as given. A new engine release
 * makes every snapshot of it again, and a search started meanwhile stops the makers: the snapshot a switch needs should
 * not wait behind one of a game the player doesn't search (board card, 2026-12-09: Cobalt's was made by the switch
 * itself, behind REX Raturdays' makers that ran to their timeout).
 */
export function orderSnapshotTargets(
  targets: SnapshotTarget[],
  searched: readonly string[],
  playsWith: SnapshotEngine,
): SnapshotTarget[] {
  const rank = (t: SnapshotTarget) => (searched.includes(t.key) ? 0 : 2) + (t.engine === playsWith ? 0 : 1);
  return targets
    .map((t, i) => ({ t, i }))
    .sort((a, b) => rank(a.t) - rank(b.t) || a.i - b.i)
    .map(({ t }) => t);
}

/** The record's entry for a target: everything that went into its snapshot. */
export async function targetStamp(target: SnapshotTarget, extra: string[]): Promise<string> {
  const parts = [target.engine, target.key, await fileStamp(target.card), await fileStamp(target.boot), ...extra];
  return createHash("sha256").update(parts.join("|")).digest("hex");
}

export class SnapshotMakers {
  private timer: ReturnType<typeof setInterval> | null = null;
  private running: AbortController | null = null;
  private pass: Promise<void> | null = null;
  /** A maker that failed is not tried again for the same inputs for a while. */
  private readonly failed = new Map<string, { stamp: string; at: number }>();
  /** When each snapshot's maker last ran (SNAPSHOT_REMAKE_MS). */
  private readonly lastRun = new Map<string, number>();
  /** When a game was last seen running (or about to): makers wait SNAPSHOT_IDLE_MS after it. */
  private lastBusy: number;

  constructor(private readonly opts: SnapshotMakersOptions) {
    // The launcher just opened: the player may be about to play.
    this.lastBusy = this.now();
  }

  private now(): number {
    return this.opts.now?.() ?? Date.now();
  }

  private idle(): boolean {
    if (this.opts.busy()) {
      this.lastBusy = this.now();
      return false;
    }
    return this.now() - this.lastBusy >= (this.opts.idleMs ?? SNAPSHOT_IDLE_MS);
  }

  start(): void {
    if (this.timer) {
      return;
    }
    this.timer = setInterval(() => this.kick(), this.opts.intervalMs ?? 30_000);
    this.kick();
  }

  dispose(): void {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
    void this.stop();
  }

  /** Looks for snapshots to make now (nothing when busy or already looking). */
  kick(): void {
    if (this.pass || !this.idle()) {
      return;
    }
    this.pass = this.run()
      .catch((err: unknown) =>
        this.opts.log(`Game switch snapshots: ${err instanceof Error ? err.message : String(err)}`),
      )
      .finally(() => {
        this.pass = null;
      });
  }

  /** A launch: the maker running stops at once (its snapshot is not kept); resolves once it has. */
  async stop(): Promise<void> {
    this.lastBusy = this.now();
    this.running?.abort();
    await this.pass;
  }

  private async readRecord(): Promise<Record<string, string>> {
    try {
      const v = JSON.parse(await fs.promises.readFile(this.opts.recordFile(), "utf8")) as unknown;
      return v && typeof v === "object" ? (v as Record<string, string>) : {};
    } catch {
      return {};
    }
  }

  private async writeRecord(record: Record<string, string>): Promise<void> {
    const file = this.opts.recordFile();
    await fs.promises.mkdir(path.dirname(file), { recursive: true });
    const tmp = `${file}.tmp`;
    await fs.promises.writeFile(tmp, JSON.stringify(record, null, 1));
    await fs.promises.rename(tmp, file);
  }

  private async run(): Promise<void> {
    const targets = await this.opts.targets();
    const record = await this.readRecord();
    for (const target of targets) {
      if (!this.idle()) {
        return;
      }
      const id = `${target.engine}/${target.key}`;
      const stamp = await targetStamp(target, await this.opts.inputs(target));
      const sav = this.opts.snapshotPath(target);
      const have = (await fileStamp(sav)) !== "none" && (await fileStamp(sav.replace(/\.sav$/, ".json"))) !== "none";
      if (record[id] === stamp && have) {
        continue;
      }
      const failure = this.failed.get(id);
      if (failure && failure.stamp === stamp && this.now() - failure.at < RETRY_AFTER_FAILURE_MS) {
        continue;
      }
      const ran = this.lastRun.get(id);
      if (ran !== undefined && this.now() - ran < SNAPSHOT_REMAKE_MS) {
        continue;
      }
      this.lastRun.set(id, this.now());
      const controller = new AbortController();
      this.running = controller;
      const t0 = Date.now();
      let made = false;
      try {
        made = await this.opts.make(target, controller.signal);
      } finally {
        this.running = null;
      }
      if (controller.signal.aborted) {
        this.opts.log(`Game switch snapshot of ${target.name} (${target.engine}) stopped: a game starts`);
        return;
      }
      if (!made) {
        this.opts.log(`Game switch snapshot of ${target.name} (${target.engine}) was not made`);
        this.failed.set(id, { stamp, at: this.now() });
        continue;
      }
      this.failed.delete(id);
      this.opts.log(`Game switch snapshot of ${target.name} (${target.engine}) made in ${Date.now() - t0} ms`);
      record[id] = stamp;
      await this.writeRecord(record);
    }
  }
}
