import type { GameHighlights, HighlightStringSearch, ReplayHighlights } from "@replays/highlights/types";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { HighlightEntry } from "../replay_file_stats/highlights/highlight_list";
import { AllHighlightsPage } from "./all_highlights_page";
import { isPicked, PICKS, togglePick } from "./highlight_filter";

const { replayService, settings } = vi.hoisted(() => ({
  replayService: {
    getAllHighlights: vi.fn(),
    onAllHighlights: () => () => undefined,
    findHighlightStrings: vi.fn(),
    searchHighlightStrings: vi.fn(),
    starredHighlightStrings: vi.fn(),
    onHighlightStrings: vi.fn(),
  },
  settings: {
    disableHighlightDetection: false,
    clipOnLrz: true,
    clipHotkeys: [],
    favoriteHighlights: [] as string[],
    manualClips: [],
    removedHotkeyClips: [] as string[],
  } as Record<string, unknown>,
}));
const services = vi.hoisted(() => ({ dolphinService: {} }));
vi.mock("@/services", () => ({ useServices: () => ({ ...services, replayService }) }));
vi.mock("@/lib/hooks/use_settings", () => ({ useSetting: (key: string) => [settings[key]] }));
vi.mock("@/components/player_search/replay_player_search", () => ({
  ReplayPlayerSearch: (p: {
    text: string;
    onTextChange: (text: string) => void;
    onChange: (tagged: unknown[]) => void;
  }) => (
    <>
      <input data-testid="search" value={p.text} onChange={(e) => p.onTextChange(e.target.value)} />
      <button data-testid="tag-bob" onClick={() => p.onChange([{ connectCode: "BOB#2" }])} />
    </>
  ),
}));
vi.mock("@/pages/match_history/list_view", () => ({ useShowInReplays: () => async () => undefined }));
vi.mock("@/pages/skins/fighter", () => ({ FighterPicker: () => null, fighterName: () => "" }));
vi.mock("@/pages/replays/replay_file_stats/highlights/highlight_list", () => ({
  comboOfManyName: () => "",
  HighlightRows: (p: {
    entries: HighlightEntry[];
    headerExtra: React.ReactNode;
    headerBelow: React.ReactNode;
    topNote: React.ReactNode;
    emptyNote: string | null;
  }) => (
    <>
      {p.headerExtra}
      {p.headerBelow}
      <div data-testid="top-note">{p.topNote}</div>
      <p data-testid="note">{p.emptyNote}</p>
      <ul>
        {p.entries.map((e) => (
          <li key={e.key}>{`${e.path} ${e.row.kind} ${e.row.startFrame}`}</li>
        ))}
      </ul>
    </>
  ),
}));

const game = (path: string, starts: number[], clip?: number): GameHighlights => ({
  path,
  date: "2026-12-20T00:00:00.000Z",
  highlights: {
    detectorVersion: 7,
    players: [],
    isTeams: false,
    recorderPort: 1,
    highlights: starts.map((startFrame) => ({
      kind: "highlight",
      attackerPort: 1,
      victimPort: 2,
      firstHitFrame: startFrame + 90,
      startFrame,
      endFrame: startFrame + 300,
      kill: true,
      score: 1,
    })),
    clips: clip ? [{ kind: "clip", port: 1, frame: clip, startFrame: clip, endFrame: clip }] : [],
  } as ReplayHighlights,
});

afterEach(cleanup);

beforeEach(() => {
  localStorage.clear();
  settings.favoriteHighlights = [];
  replayService.getAllHighlights.mockResolvedValue({ games: [game("a", [100], 700)], pending: 0, total: 1 });
  replayService.findHighlightStrings.mockReset().mockResolvedValue({ done: 1, total: 1 });
  replayService.onHighlightStrings.mockReset().mockReturnValue(() => undefined);
  replayService.starredHighlightStrings.mockReset().mockResolvedValue({ games: [], capped: false });
  replayService.searchHighlightStrings.mockReset().mockImplementation(async ({ criteria }: HighlightStringSearch) => ({
    games: criteria.maxMissed === 0 ? [] : [game("a", [100, 400]), game("b", [200])],
    capped: false,
  }));
});

const rows = (page: ReturnType<typeof render>) =>
  Array.from(page.container.querySelectorAll("li")).map((li) => li.textContent);

describe("the Highlights tab's player search", () => {
  // Ann (this machine's player) against Bob, with Cat in it too: a highlight of Ann's on Bob, and a hotkey clip.
  beforeEach(() => {
    const played = game("a", [100], 700);
    played.highlights.players = ["Ann", "Bob", "Cat"].map((displayName, i) => ({
      port: i + 1,
      displayName,
      connectCode: `${displayName.toUpperCase()}#${i + 1}`,
    })) as ReplayHighlights["players"];
    replayService.getAllHighlights.mockResolvedValue({ games: [played], pending: 0, total: 1 });
  });

  it("finds a hotkey clip by anyone in its game, a highlight by the two in it (bug report #1065)", async () => {
    const page = render(<AllHighlightsPage />);
    const both = ["a highlight 100", "a clip 700"];
    await waitFor(() => expect(rows(page)).toEqual(both));
    const search = (value: string) => {
      fireEvent.change(page.getByTestId("search"), { target: { value } });
      return rows(page);
    };
    expect(search("ann")).toEqual(both);
    expect(search("bob")).toEqual(both);
    expect(search("cat")).toEqual(["a clip 700"]);
    expect(search("dan")).toEqual([]);
    search("");
    fireEvent.click(page.getByTestId("tag-bob"));
    expect(rows(page)).toEqual(both);
  });
});

describe("the Highlights tab's filter", () => {
  it("has the detector's highlights and reads no replay until it is used", async () => {
    const page = render(<AllHighlightsPage />);
    await waitFor(() => expect(rows(page)).toEqual(["a highlight 100", "a clip 700"]));
    expect(replayService.findHighlightStrings).not.toHaveBeenCalled();
    expect(replayService.searchHighlightStrings).not.toHaveBeenCalled();
  });

  it("lists what fits with the clips, is kept, and goes back on Reset", async () => {
    const page = render(<AllHighlightsPage />);
    fireEvent.click(page.getByTestId("highlight-filter"));
    await waitFor(() => expect(replayService.findHighlightStrings).toHaveBeenCalledTimes(1));
    fireEvent.click(page.getByTestId("highlight-pick-kos"));
    const filtered = ["a highlight 100", "a highlight 400", "a clip 700", "b highlight 200"];
    await waitFor(() => expect(rows(page)).toEqual(filtered));
    expect(replayService.searchHighlightStrings).toHaveBeenLastCalledWith({
      criteria: { kill: true },
      whose: "all",
      order: "newest",
    });
    expect(page.getByTestId("highlight-filter-count").textContent).toMatch(/highlights/);

    expect(page.getByTestId("highlight-filter-set").textContent).toBe("1");

    // The page opened again: the section is as it was left too.
    page.unmount();
    const again = render(<AllHighlightsPage />);
    await waitFor(() => expect(rows(again)).toEqual(filtered));
    expect(again.getByTestId("highlight-filter").getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(again.getByTestId("highlight-filter"));
    expect(again.getByTestId("highlight-filter").getAttribute("aria-expanded")).toBe("false");
    expect(rows(again)).toEqual(filtered);
    fireEvent.click(again.getByTestId("highlight-filter-reset"));
    await waitFor(() => expect(rows(again)).toEqual(["a highlight 100", "a clip 700"]));
  });

  it("asks for one search at a time, then for the last one picked (bug report #1066)", async () => {
    const answers: ((found: { games: GameHighlights[]; capped: boolean }) => void)[] = [];
    replayService.searchHighlightStrings.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
    const asked = () =>
      replayService.searchHighlightStrings.mock.calls.map(([s]) => (s as HighlightStringSearch).criteria);
    const answer = async (path: string) =>
      act(async () => answers[answers.length - 1]({ games: [game(path, [100])], capped: false }));
    const page = render(<AllHighlightsPage />);
    const pick = (id: string) => fireEvent.click(page.getByTestId(`highlight-pick-${id}`));
    pick("kos");
    pick("fast");
    pick("kos");
    pick("no-missed");
    pick("fast");
    expect(asked()).toEqual([{ kill: true }]);
    // The first one's answer is no longer the list's; the last one is asked for, those between are not.
    await answer("first");
    expect(rows(page)).not.toContain("first highlight 100");
    expect(page.getByTestId("top-note").textContent).not.toBe("");
    expect(asked()).toEqual([{ kill: true }, { maxMissed: 0 }]);
    await answer("last");
    expect(rows(page)).toContain("last highlight 100");
    expect(page.getByTestId("top-note").textContent).toBe("");

    // Turned off while one is asked for: nothing more is, and the list is the detector's.
    pick("fast");
    pick("fast");
    pick("no-missed");
    await answer("late");
    expect(asked()).toHaveLength(3);
    expect(rows(page)).toEqual(["a highlight 100", "a clip 700"]);
  });

  it("searches once a slider is let go, and says when nothing fits", async () => {
    replayService.getAllHighlights.mockResolvedValue({ games: [game("a", [100])], pending: 0, total: 1 });
    const page = render(<AllHighlightsPage />);
    fireEvent.click(page.getByTestId("highlight-filter"));
    const slider = page.getByTestId("highlight-filter-minMoves").querySelector("input")!;
    fireEvent.change(slider, { target: { value: 5 } });
    await waitFor(() =>
      expect(replayService.searchHighlightStrings.mock.calls.at(-1)?.[0].criteria).toEqual({ minMoves: 5 }),
    );
    // Back at its end it is no limit, and the list the detector's.
    fireEvent.change(slider, { target: { value: 2 } });
    await waitFor(() => expect(rows(page)).toEqual(["a highlight 100"]));

    fireEvent.click(page.getByTestId("highlight-pick-no-missed"));
    await waitFor(() => expect(page.getByTestId("note").textContent).toBe("No highlights match the filter."));
  });

  it("searches again as more replays have been looked through, and once at the end", async () => {
    vi.useFakeTimers();
    try {
      localStorage.setItem("highlightFilter", '{"kill":true}');
      let say: (p: { done: number; total: number }) => void = () => undefined;
      replayService.onHighlightStrings.mockImplementation((handle) => {
        say = handle;
        return () => undefined;
      });
      replayService.findHighlightStrings.mockResolvedValue({ done: 0, total: 2 });
      render(<AllHighlightsPage />);
      const searches = () => replayService.searchHighlightStrings.mock.calls.length;
      await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
      expect(searches()).toBe(1);
      await act(async () => void (await vi.advanceTimersByTimeAsync(3000)));
      expect(searches()).toBe(2);
      await act(async () => say({ done: 2, total: 2 }));
      expect(searches()).toBe(3);
      await act(async () => void (await vi.advanceTimersByTimeAsync(9000)));
      expect(searches()).toBe(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it("Favorites has the starred ones only the filter finds, with the filter off", async () => {
    settings.favoriteHighlights = ["a|highlight|100", "b|highlight|200", "a|clip|700"];
    replayService.starredHighlightStrings.mockResolvedValue({
      games: [game("a", [100]), game("b", [200])],
      capped: false,
    });
    const page = render(<AllHighlightsPage />);
    fireEvent.mouseDown(page.getByTestId("highlights-view").querySelector('[role="combobox"]')!);
    fireEvent.click(page.getByText("Favorites"));
    await waitFor(() => expect(rows(page)).toEqual(["a highlight 100", "a clip 700", "b highlight 200"]));
    expect(replayService.starredHighlightStrings).toHaveBeenLastCalledWith([
      { path: "a", startFrame: 100 },
      { path: "b", startFrame: 200 },
    ]);
  });
});

describe("the quick picks", () => {
  const sets = (id: string) => PICKS.find((p) => p.id === id)!.sets;
  it("go together, and one turned off takes what it set, and the picks that need it", () => {
    const both = togglePick(togglePick({ minInputsPerSecond: 8 }, sets("zero-to-death")), sets("combos"));
    expect(both).toEqual({ minInputsPerSecond: 8, kill: true, maxStartPercent: 0, minMoves: 4, minDamage: 30 });
    expect(isPicked(both, sets("kos"))).toBe(true);
    expect(togglePick(both, sets("kos"))).toEqual({ minInputsPerSecond: 8, minMoves: 4, minDamage: 30 });
    expect(togglePick(both, sets("combos"))).toEqual({ minInputsPerSecond: 8, kill: true, maxStartPercent: 0 });
  });
});
