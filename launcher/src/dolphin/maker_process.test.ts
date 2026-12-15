import { EventEmitter } from "events";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { MakerChild } from "./maker_process";
import { endMaker, killMakersNow, MAKER_END_GRACE_MS, makersRunning, trackMaker } from "./maker_process";

/** A maker's process that ends on the signals in `endsOn` (none: it ignores SIGTERM, as a stuck one did). */
class FakeMaker extends EventEmitter implements MakerChild {
  pid = 4242;
  exitCode: number | null = null;
  signalCode: NodeJS.Signals | null = null;
  signals: string[] = [];
  constructor(private readonly endsOn: NodeJS.Signals[]) {
    super();
  }
  kill(signal: NodeJS.Signals = "SIGTERM"): boolean {
    this.signals.push(signal);
    if (this.endsOn.includes(signal)) {
      this.signalCode = signal;
      this.emit("exit", null, signal);
    }
    return true;
  }
}

describe("snapshot maker processes", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    killMakersNow();
    vi.useRealTimers();
  });

  it("kills a maker that ignores SIGTERM once the grace is over", () => {
    const child = new FakeMaker(["SIGKILL"]);
    const log = vi.fn();
    endMaker(child, log);
    expect(child.signals).toEqual(["SIGTERM"]);
    vi.advanceTimersByTime(MAKER_END_GRACE_MS - 1);
    expect(child.signals).toEqual(["SIGTERM"]);
    vi.advanceTimersByTime(1);
    expect(child.signals).toEqual(["SIGTERM", "SIGKILL"]);
    expect(log).toHaveBeenCalledOnce();
  });

  it("leaves a maker that ended on SIGTERM alone", () => {
    const child = new FakeMaker(["SIGTERM", "SIGKILL"]);
    const log = vi.fn();
    endMaker(child, log);
    vi.advanceTimersByTime(MAKER_END_GRACE_MS * 2);
    expect(child.signals).toEqual(["SIGTERM"]);
    expect(log).not.toHaveBeenCalled();
  });

  it("sends nothing to a maker that already ended", () => {
    const child = new FakeMaker([]);
    child.exitCode = 0;
    endMaker(child, vi.fn());
    vi.advanceTimersByTime(MAKER_END_GRACE_MS * 2);
    expect(child.signals).toEqual([]);
  });

  it("kills the makers still running when the launcher quits, not those that ended", () => {
    const stuck = new FakeMaker(["SIGKILL"]);
    const done = new FakeMaker(["SIGKILL"]);
    trackMaker(stuck);
    trackMaker(done);
    expect(makersRunning()).toBe(2);
    done.exitCode = 0;
    done.emit("exit", 0, null);
    expect(makersRunning()).toBe(1);
    killMakersNow();
    expect(stuck.signals).toEqual(["SIGKILL"]);
    expect(done.signals).toEqual([]);
    expect(makersRunning()).toBe(0);
  });
});
