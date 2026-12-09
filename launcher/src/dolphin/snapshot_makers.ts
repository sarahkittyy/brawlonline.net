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

export async function contentStamp(file: string): Promise<string> {
  try {
    return createHash("sha256")
      .update(await fs.promises.readFile(file))
      .digest("hex")
      .slice(0, 16);
  } catch {
    return "none";
  }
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

  constructor(private readonly opts: SnapshotMakersOptions) {}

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
    if (this.pass || this.opts.busy()) {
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
      if (this.opts.busy()) {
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
      if (failure && failure.stamp === stamp && Date.now() - failure.at < RETRY_AFTER_FAILURE_MS) {
        continue;
      }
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
        this.failed.set(id, { stamp, at: Date.now() });
        continue;
      }
      this.failed.delete(id);
      this.opts.log(`Game switch snapshot of ${target.name} (${target.engine}) made in ${Date.now() - t0} ms`);
      record[id] = stamp;
      await this.writeRecord(record);
    }
  }
}
