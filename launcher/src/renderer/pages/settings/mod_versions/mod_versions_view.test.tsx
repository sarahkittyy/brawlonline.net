import type { GameEntry, GameOnDisk, GamesState } from "@dolphin/games/types";
import type { PPlusVersionInfo, PPlusVersionsInfo } from "@dolphin/types";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { buildVersionGames, olderRows } from "./mod_versions_model";
import { ModVersionsView } from "./mod_versions_view";

const GB = 1e9;
const MB = 1e6;

const pplusState = (release: string, over: Partial<PPlusVersionInfo> = {}): PPlusVersionInfo => ({
  release,
  current: false,
  playable: true,
  filesReady: false,
  cardReady: false,
  downloadBytes: 49e6,
  filesBytes: 0,
  cardBytes: 0,
  ...over,
});

const pplus = (over: Partial<PPlusVersionsInfo> = {}): PPlusVersionsInfo => ({
  current: "v3.2.1",
  states: [
    pplusState("v3.2.0", {
      filesReady: true,
      cardReady: true,
      filesBytes: 69e6,
      cardBytes: 2 * GB,
      kept: { reason: "update", at: "2026-10-20T10:00:00.000Z", to: "v3.2.1" },
    }),
    pplusState("v3.2.1", { current: true }),
  ],
  currentCardBytes: 2 * GB,
  asideCards: [{ release: "v3.2.0", path: "C:/User/Wii/sd (Project+ v3.2.0).raw", bytes: 2 * GB }],
  ...over,
});

// Raturdays' newest is the catalog's 1.2.0 BETA, 1.1.1 kept for a replay; REX's catalog has 2 and 1, 1 is here.
const entry = (id: string, name: string, release: string, releases: string[] = []): GameEntry =>
  ({
    game: { id, name, release, releases: releases.map((r) => ({ release: r })) },
    status: "installed",
  } as unknown as GameEntry);

const games = (job: GamesState["job"] = null): GamesState => ({
  catalog: "ready",
  coversUrl: "",
  games: [
    entry("rex-raturdays", "REX Raturdays TE", "1.2.0 BETA", ["1.1.1"]),
    entry("rex", "REX", "Release 0½ Hotfix 1", ["Release 0½"]),
    entry("cobalt-x", "Cobalt X", "1.34", ["1.33"]),
  ],
  job,
  error: null,
});

const disk: GameOnDisk[] = [
  { id: "cobalt-x", name: "Cobalt X", release: "1.34", bytes: 1.7 * GB, releases: [] },
  {
    id: "rex-raturdays",
    name: "REX Raturdays TE",
    release: "1.2.0 BETA",
    bytes: 4 * GB,
    releases: [{ release: "1.1.1", bytes: 3.9 * GB, reason: "replay", at: "2026-12-03T10:00:00.000Z" }],
  },
  { id: "rex", name: "REX", release: "Release 0½", bytes: 2.1 * GB, releases: [] },
];

describe("buildVersionGames", () => {
  it("lists Project+ first, then the games by size, one row per release", () => {
    const list = buildVersionGames({ pplus: pplus(), disk, games: games(), counts: null });
    expect(list.map((g) => g.name)).toEqual(["Project+", "REX Raturdays TE", "REX", "Cobalt X"]);
    // Project+'s v3.2.0: its files, its replay card and its card put aside are one row.
    const [current, older] = list[0].rows;
    expect(list[0].rows).toHaveLength(2);
    expect(current).toMatchObject({ release: "v3.2.1", latest: true, bytes: 2 * GB, action: { kind: "remove" } });
    expect(older).toMatchObject({
      release: "v3.2.0",
      forReplays: true,
      bytes: 69e6 + 4 * GB,
      note: { kind: "update", to: "v3.2.1" },
      action: { kind: "remove" },
      asidePaths: ["C:/User/Wii/sd (Project+ v3.2.0).raw"],
    });
    expect(list[0].deletable).toBe(false);
    const raturdays = list[1];
    expect(raturdays.rows.map((r) => [r.release, r.latest ?? false, r.forReplays ?? false, r.action.kind])).toEqual([
      ["1.2.0 BETA", true, false, "none"],
      ["1.1.1", false, true, "remove"],
    ]);
    expect(raturdays.rows[1].note).toEqual({ kind: "replay", at: "2026-12-03T10:00:00.000Z" });
    expect(raturdays.bytes).toBe(7.9 * GB);
    // REX is on an older release than the catalog's: Installed, Update.
    expect(list[2].rows[0]).toMatchObject({ installed: true, action: { kind: "update" } });
  });

  it("does not list a card put aside of a release it has no files for", () => {
    const list = buildVersionGames({
      pplus: pplus({ asideCards: [{ release: "v3.1.5", path: "sd (Project+ v3.1.5).raw", bytes: 2 * GB }] }),
      disk: [],
      games: null,
      counts: null,
    });
    expect(list[0].rows.map((r) => [r.release, r.note?.kind, r.action.kind])).toEqual([
      ["v3.2.1", undefined, "remove"],
      ["v3.2.0", "update", "remove"],
    ]);
  });

  it("counts the replays per release and offers an older release only when there are replays of it", () => {
    const counts = [
      { gameBuild: null, pplusRelease: "v3.2.0", count: 412 },
      { gameBuild: null, pplusRelease: "v3.2.1", count: 1000 },
      { gameBuild: null, pplusRelease: null, count: 8 },
    ];
    const list = buildVersionGames({ pplus: pplus(), disk, games: games(), counts });
    expect(list[0].rows.map((r) => r.replays)).toEqual([1008, 412]);
    // No replays of Cobalt X 1.33 or REX's Release 0½ here: not offered (REX's is the one installed anyway).
    expect(list.find((g) => g.id === "cobalt-x")!.rows).toHaveLength(1);
    expect(list.find((g) => g.id === "cobalt-x")!.rows[0].replays).toBe(0);
  });

  it("shows a kept release's download on its own row", () => {
    const job = { id: "cobalt-x", release: "1.33", phase: "download" as const, done: 300, total: 1000 };
    const list = buildVersionGames({ pplus: null, disk, games: games(job), counts: [] });
    const cobalt = list.find((g) => g.id === "cobalt-x")!;
    expect(cobalt.rows[1]).toMatchObject({
      release: "1.33",
      bytes: null,
      job: { phase: "download", done: 300, total: 1000 },
    });
    expect(cobalt.rows[0].job).toBeUndefined();
  });

  it("lists every older release for Remove older versions", () => {
    const list = buildVersionGames({ pplus: pplus(), disk, games: games(), counts: null });
    expect(olderRows(list).map((r) => r.key)).toEqual(["pplus|v3.2.0", "rex-raturdays|1.1.1"]);
  });

  it("lets Project+'s own release be removed, and downloaded again once it is gone", () => {
    const here = buildVersionGames({ pplus: pplus(), disk, games: games(), counts: null })[0].rows[0];
    expect(here).toMatchObject({
      key: "pplus|v3.2.1",
      latest: true,
      bytes: 2 * GB,
      action: { kind: "remove" },
      target: { kind: "pplus", release: "v3.2.1", own: true },
    });
    const gone = buildVersionGames({ pplus: pplus({ currentCardBytes: 0 }), disk, games: games(), counts: null })[0];
    expect(gone.rows[0]).toMatchObject({
      key: "pplus|v3.2.1",
      latest: true,
      bytes: null,
      action: { kind: "download" },
    });
    // Its older releases stay, and its card's size no longer counts.
    expect(gone.rows.map((r) => r.key)).toEqual(["pplus|v3.2.1", "pplus|v3.2.0"]);
    expect(gone.bytes).toBe(69e6 + 2 * GB + 2 * GB);
  });
});

describe("ModVersionsView", () => {
  afterEach(cleanup);

  const view = (over: Partial<Parameters<typeof ModVersionsView>[0]> = {}) => {
    const props = {
      games: buildVersionGames({ pplus: pplus(), disk, games: games(), counts: null }),
      coversUrl: null,
      busy: false,
      onRemove: vi.fn(),
      onDownload: vi.fn(),
      onUpdate: vi.fn(),
      onCancel: vi.fn(),
      onDeleteGame: vi.fn(),
      onOpenFolder: vi.fn(),
      ...over,
    };
    return { props, ...render(<ModVersionsView {...props} />) };
  };

  it("marks the older releases kept for replays and says how they came", () => {
    view();
    expect(screen.getAllByText("For replays")).toHaveLength(2);
    expect(screen.getByText(/^Kept when Project\+ updated to v3\.2\.1 · /)).toBeTruthy();
    expect(screen.getByText(/^Downloaded to play a replay · /)).toBeTruthy();
    // One row per release: Project+ has two.
    const pplusCard = screen.getAllByTestId("version-game")[0];
    expect(within(pplusCard).getAllByTestId("version-row")).toHaveLength(2);
    // Project+ can't be deleted; the games can.
    expect(within(pplusCard).queryByText("Delete locally")).toBeNull();
    expect(screen.getAllByText("Delete locally")).toHaveLength(3);
  });

  it("asks before removing a release, listing what goes, then removes it", () => {
    const { props } = view();
    const raturdays = screen.getAllByTestId("version-game")[1];
    fireEvent.click(within(raturdays).getByText("Remove"));
    expect(screen.getByText("Delete REX Raturdays TE 1.1.1?")).toBeTruthy();
    expect(props.onRemove).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("Yes"));
    expect(props.onRemove).toHaveBeenCalledWith([expect.objectContaining({ key: "rex-raturdays|1.1.1" })]);
  });

  it("asks before removing Project+'s own release, then removes it", () => {
    const { props } = view();
    const pplusCard = screen.getAllByTestId("version-game")[0];
    const own = within(pplusCard).getAllByTestId("version-row")[0];
    fireEvent.click(within(own).getByText("Remove"));
    // (the test build leaves the messages' {0} as it is)
    expect(screen.getByText(/^Delete Project\+ .*\?$/)).toBeTruthy();
    fireEvent.click(screen.getByText("Yes"));
    expect(props.onRemove).toHaveBeenCalledWith([
      expect.objectContaining({ key: "pplus|v3.2.1", target: { kind: "pplus", release: "v3.2.1", own: true } }),
    ]);
  });

  it("offers Project+'s own release again once it is removed", () => {
    const { props } = view({
      games: buildVersionGames({ pplus: pplus({ currentCardBytes: 0 }), disk, games: games(), counts: null }),
    });
    const own = within(screen.getAllByTestId("version-game")[0]).getAllByTestId("version-row")[0];
    expect(within(own).getByText("Not downloaded")).toBeTruthy();
    fireEvent.click(within(own).getByText("Download"));
    expect(props.onDownload).toHaveBeenCalledWith(expect.objectContaining({ key: "pplus|v3.2.1" }));
  });

  it("asks before deleting a game, then deletes it", () => {
    const { props } = view();
    const raturdays = screen.getAllByTestId("version-game")[1];
    fireEvent.click(within(raturdays).getByText("Delete locally"));
    expect(screen.getByText("Delete REX Raturdays TE?")).toBeTruthy();
    fireEvent.click(screen.getByText("No"));
    expect(props.onDeleteGame).not.toHaveBeenCalled();
    fireEvent.click(within(raturdays).getByText("Delete locally"));
    fireEvent.click(screen.getByText("Yes"));
    expect(props.onDeleteGame).toHaveBeenCalledWith(expect.objectContaining({ id: "rex-raturdays" }));
  });

  it("removes every older release from the head's button, after asking", () => {
    const { props } = view();
    fireEvent.click(screen.getByText(/^Remove older versions \(/));
    // (the confirmation lists both)
    expect(screen.getAllByText(/1\.1\.1/).length).toBeGreaterThan(1);
    fireEvent.click(screen.getByText("Yes"));
    expect(props.onRemove).toHaveBeenCalledWith([
      expect.objectContaining({ key: "pplus|v3.2.0" }),
      expect.objectContaining({ key: "rex-raturdays|1.1.1" }),
    ]);
  });

  it("updates a game on an older release, and has no head button with nothing older here", () => {
    const { props } = view({
      games: buildVersionGames({
        pplus: pplus({ states: [], asideCards: [] }),
        disk: [disk[2]],
        games: games(),
        counts: null,
      }),
    });
    expect(screen.queryByText(/^Remove older versions/)).toBeNull();
    fireEvent.click(screen.getByText("Update"));
    expect(props.onUpdate).toHaveBeenCalledWith(expect.objectContaining({ id: "rex" }));
  });

  it("shows an update's copy from the card here as a check, not as a download of the card's size twice", () => {
    const job = (phase: "check" | "download", done: number, total: number) =>
      buildVersionGames({ pplus: null, disk, games: games({ id: "cobalt-x", phase, done, total }), counts: null });
    view({ games: job("check", 15.8 * GB, 16 * GB) });
    expect(screen.getByText("Checking files… 98%")).toBeTruthy();
    expect(screen.queryByText(/^Downloading /)).toBeNull();
    cleanup();
    view({ games: job("download", 14 * MB, 57 * MB) });
    expect(screen.getByText(/^Downloading /)).toBeTruthy();
  });
});
