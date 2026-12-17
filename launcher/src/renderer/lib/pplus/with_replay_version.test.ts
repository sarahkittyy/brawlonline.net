import type { ReplayPlayChoice, ReplayPlayResult } from "@dolphin/types";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useReplayVersionDialog } from "./replay_version_dialog";
import { withRenderVersion, withReplayVersion } from "./with_replay_version";

const cobalt: ReplayPlayResult = {
  status: "unplayable",
  release: "Cobalt 1.35.2",
  current: "3.2.1",
  mod: true,
  game: "cobalt-1.35.2",
};
const playing: ReplayPlayResult = { status: "playing", release: "mod:cobalt-1.35.2", skipped: 0 };

/** Answers the dialog's next question with `answer`, and records what it showed. */
function answerDialog(answers: string[], shown: unknown[]) {
  return useReplayVersionDialog.subscribe((s) => {
    if (s.view && s.resolve) {
      shown.push(s.view);
      const resolve = s.resolve;
      useReplayVersionDialog.setState({ resolve: null });
      resolve(answers.shift() ?? "cancel");
    }
  });
}

describe("a replay of a mod that isn't on this PC (card 1298)", () => {
  const install = vi.fn();
  const installRelease = vi.fn();
  let unsubscribe: () => void = () => undefined;

  beforeEach(() => {
    install.mockReset();
    install.mockResolvedValue({ games: [] });
    installRelease.mockReset();
    installRelease.mockResolvedValue({ games: [] });
    (window as any).launcher = {
      games: { install, installRelease, getState: vi.fn().mockResolvedValue({ games: [] }) },
    };
  });
  afterEach(() => {
    unsubscribe();
    useReplayVersionDialog.setState({ view: null, resolve: null });
  });

  it("offers the catalog's download, then plays the replay on it", async () => {
    const shown: any[] = [];
    unsubscribe = answerDialog(["download"], shown);
    const calls: ReplayPlayChoice[] = [];
    const result = await withReplayVersion(async (choice) => {
      calls.push(choice);
      return calls.length === 1 ? cobalt : playing;
    });
    expect(shown[0]).toMatchObject({ kind: "unplayable", mod: true, download: true });
    expect(install).toHaveBeenCalledWith("cobalt-x");
    expect(calls).toEqual(["auto", "auto"]);
    expect(result).toEqual(playing);
  });

  it("gets an older release the catalog keeps for a replay played on it (a retired entry of mm's table)", async () => {
    const shown: any[] = [];
    unsubscribe = answerDialog(["download"], shown);
    const calls: ReplayPlayChoice[] = [];
    const older: ReplayPlayResult = { ...cobalt, release: "Cobalt 1.34", game: "cobalt-1.34" };
    await withReplayVersion(async (choice) => {
      calls.push(choice);
      return calls.length === 1 ? older : playing;
    });
    expect(shown[0]).toMatchObject({ kind: "unplayable", mod: true, download: true });
    expect(installRelease).toHaveBeenCalledWith("cobalt-x", "1.34", "replay");
    expect(install).not.toHaveBeenCalled();
  });

  it("offers the download once: another release of the mod stays unplayable", async () => {
    const shown: any[] = [];
    unsubscribe = answerDialog(["download", "cancel"], shown);
    const result = await withReplayVersion(async () => cobalt);
    expect(install).toHaveBeenCalledTimes(1);
    expect(shown.map((v) => v.download)).toEqual([true, false]);
    expect(result).toBeNull();
  });

  it("offers no download for a mod the catalog doesn't have", async () => {
    const shown: any[] = [];
    unsubscribe = answerDialog(["cancel"], shown);
    const result = await withReplayVersion(async () => ({ ...cobalt, game: undefined, release: "SomeMod" }));
    expect(shown[0]).toMatchObject({ kind: "unplayable", download: false });
    expect(install).not.toHaveBeenCalled();
    expect(result).toBeNull();
  });

  it("renders after the download too", async () => {
    const shown: any[] = [];
    unsubscribe = answerDialog(["download"], shown);
    let n = 0;
    const jobs = await withRenderVersion(async () =>
      ++n === 1 ? cobalt : { status: "queued", jobs: [{ jobId: "j" } as any] },
    );
    expect(shown[0]).toMatchObject({ purpose: "render", download: true });
    expect(jobs).toEqual([{ jobId: "j" }]);
  });
});
