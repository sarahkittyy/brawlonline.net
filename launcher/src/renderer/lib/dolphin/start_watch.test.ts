import log from "electron-log";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { START_BEAT_MS, START_SLOW_MS, startStep, watchStart } from "./start_watch";

vi.mock("electron-log", () => ({ default: { warn: vi.fn() } }));

const warned = () => vi.mocked(log.warn).mock.calls.map((call) => call[0]);

describe("watchStart", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.mocked(log.warn).mockClear();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("says nothing of a start that is quick", async () => {
    await watchStart("Play", async () => {
      startStep("the game's start (launchNetplayDolphin)");
      await vi.advanceTimersByTimeAsync(START_SLOW_MS - 1);
    });
    await vi.advanceTimersByTimeAsync(START_SLOW_MS);
    expect(warned()).toEqual([]);
  });

  it("names the step a slow start waits at, and says when it ends", async () => {
    let finish = () => {};
    const done = watchStart("Play Unranked of 4 games", async () => {
      startStep("the games' cards and pictures (prepareSearchGames)");
      await vi.advanceTimersByTimeAsync(3000);
      // A hand-off inside it names its steps in this line, and logs none of its own.
      await watchStart("Sending the game to Unranked", async () => {
        startStep("the running game's answer (joinRoomInGame)");
        await new Promise<void>((resolve) => (finish = resolve));
      });
      return "started";
    });
    await vi.advanceTimersByTimeAsync(START_SLOW_MS);
    expect(warned()).toEqual([
      "Play Unranked of 4 games: still starting after 20 s, waiting for the running game's answer (joinRoomInGame)",
    ]);
    await vi.advanceTimersByTimeAsync(95_000);
    finish();
    await expect(done).resolves.toBe("started");
    expect(warned()[1]).toBe(
      "Play Unranked of 4 games: done after 118.0 s, the last step the running game's answer (joinRoomInGame)",
    );
  });

  it("tells the app of each step, every few seconds, and of the end", async () => {
    const tellStart = vi.fn();
    vi.stubGlobal("launcher", { common: { tellStart } });
    let finish = () => {};
    const done = watchStart("Play Unranked of REX", async () => {
      startStep("the switch to rex-0.5 (setGame)");
      await new Promise<void>((resolve) => (finish = resolve));
    });
    const at = { what: "Play Unranked of REX", step: "the switch to rex-0.5 (setGame)" };
    expect(tellStart.mock.calls).toEqual([[{ ...at, step: "" }], [at]]);
    await vi.advanceTimersByTimeAsync(2 * START_BEAT_MS);
    expect(tellStart.mock.calls.slice(2)).toEqual([[at], [at]]);
    finish();
    await done;
    expect(tellStart).toHaveBeenLastCalledWith(null);
    await vi.advanceTimersByTimeAsync(3 * START_BEAT_MS);
    expect(tellStart).toHaveBeenCalledTimes(5);
    vi.unstubAllGlobals();
  });

  it("watches the next start afresh after one that failed", async () => {
    await expect(
      watchStart("Play", async () => {
        startStep("the account's data (settledAccount)");
        throw new Error("no");
      }),
    ).rejects.toThrow("no");
    const next = watchStart("Sending the game to create", () => new Promise<void>(() => {}));
    void next;
    await vi.advanceTimersByTimeAsync(START_SLOW_MS);
    expect(warned()).toEqual(["Sending the game to create: still starting after 20 s"]);
  });
});
