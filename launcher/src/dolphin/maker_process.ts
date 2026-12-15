// The hidden game switch snapshot makers' processes (manager._makeDolphinSnapshot, _makeEmissarySnapshot): how one
// is ended, and that none outlives the launcher. A maker runs unseen, so one left running runs until the PC shuts
// down: a Linux PC's EmissaryRecomp v0.7.18 maker, started a minute before its launcher quit, ran on for days and
// wrote 56 GiB into its console.log (Brawl Online's board, 2026-12-15). That release kept no snapshots on Linux, so
// it never stopped by itself, and nothing ended it when the launcher quit.

/** The part of a ChildProcess a maker's end needs. */
export type MakerChild = {
  readonly pid?: number;
  readonly exitCode: number | null;
  readonly signalCode: NodeJS.Signals | null;
  kill(signal?: NodeJS.Signals): boolean;
  once(event: "exit", listener: () => void): unknown;
  once(event: "error", listener: (err: Error) => void): unknown;
};

/** A maker asked to end (SIGTERM) and still running after this long is killed (SIGKILL). */
export const MAKER_END_GRACE_MS = 5000;

const running = new Set<MakerChild>();

function ended(child: MakerChild): boolean {
  return child.exitCode !== null || child.signalCode !== null;
}

/** A maker just started: killed with the launcher (killMakersNow) unless it has ended by then. */
export function trackMaker(child: MakerChild): void {
  running.add(child);
  child.once("exit", () => running.delete(child));
  child.once("error", () => running.delete(child));
}

/**
 * Ends a maker: SIGTERM (Windows: TerminateProcess), then SIGKILL if it is still running `graceMs` later. On Linux
 * and macOS EmissaryRecomp takes SIGTERM as its window's close, which its game's thread handles: one stuck there
 * never ends from it.
 */
export function endMaker(child: MakerChild, log: (message: string) => void, graceMs = MAKER_END_GRACE_MS): void {
  if (ended(child)) {
    return;
  }
  child.kill();
  const timer = setTimeout(() => {
    if (!ended(child)) {
      log(`A game switch snapshot maker (pid ${child.pid}) did not end ${graceMs} ms after it was asked to: killed`);
      child.kill("SIGKILL");
    }
  }, graceMs);
  timer.unref?.();
  child.once("exit", () => clearTimeout(timer));
}

/** The launcher quits: every maker still running is killed at once. */
export function killMakersNow(): void {
  for (const child of running) {
    if (!ended(child)) {
      try {
        child.kill("SIGKILL");
      } catch {
        // (gone meanwhile)
      }
    }
  }
  running.clear();
}

/** How many makers run now (tests). */
export function makersRunning(): number {
  return running.size;
}
