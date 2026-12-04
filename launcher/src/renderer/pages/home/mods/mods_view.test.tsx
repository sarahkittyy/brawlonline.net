import type { ModBuild, ModRoomStatus, ModsState } from "@dolphin/mods/types";
import { act, cleanup, fireEvent, render, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { CodesMessages } from "./codes.messages";
import { ModsMessages as Messages } from "./mods.messages";
import type { ModsViewProps } from "./mods_view";
import { ModsView, railFitsBeside } from "./mods_view";

const minus: ModBuild = {
  id: "minus",
  name: "Brawl Minus",
  discPath: "C:/Games/Brawl.iso",
  launcherPath: "C:/Games/Minus/minus.dol",
  sdPath: "C:/Games/Minus/sd.raw",
  hash: "3f9a1c07" + "0".repeat(56),
  hashKey: "k",
};

const room = (you: number): ModRoomStatus => ({
  version: 1,
  kind: you === 1 ? "host" : "join",
  state: "in",
  error: "",
  room: {
    code: "KFQB",
    public: false,
    build: { hash: minus.hash!, name: "Brawl Minus" },
    host: 1,
    you,
    slots: [
      { slot: 1, open: true, player: { displayName: "Ann", connectCode: "ANN#1", controller: "gc", connected: true } },
      {
        slot: 2,
        open: true,
        player: { displayName: "Bob", connectCode: "BOB#2", controller: "wiimote", connected: true },
      },
      { slot: 3, open: true },
      { slot: 4, open: false },
    ],
  },
  session: { phase: "running", players: 2, peers: [{ slot: 2, connected: true, rttMs: 41.6 }] },
  lastRequest: null,
  pid: 1,
  updatedAt: "2026-10-12T20:00:00Z",
});

const nsmbw: ModBuild = {
  id: "nsmbw",
  name: "New Super Mario Bros. Wii",
  discPath: "C:/Games/NSMBW.rvz",
  launcherPath: null,
  sdPath: null,
  gameId: "SMNE01",
  platform: "wii",
  hash: "bb372e26" + "0".repeat(56),
  hashKey: "k",
};

type ViewState = Omit<ModsState, "controller" | "controllers" | "lastError" | "hashing"> & Partial<ModsState>;

const props = (state: ViewState | null, extra: Partial<ModsViewProps> = {}): ModsViewProps => ({
  state: state && {
    controller: "gc",
    lastError: null,
    hashing: {},
    controllers: {
      gc: [{ index: 1, device: "XInput/0/Gamepad", label: "Xbox controller" }],
      wiimote: [{ index: 1, device: "", label: "Real Wii Remote", real: true }],
    },
    ...state,
  },
  publicRooms: { kind: "ready", rooms: [] },
  onLogIn: vi.fn(),
  hashProgress: {},
  startingBuildId: null,
  error: null,
  onControllerChange: vi.fn(),
  onConfigureControllers: vi.fn(),
  onRefreshControllers: vi.fn(),
  onDismissError: vi.fn(),
  onAddBuild: vi.fn(),
  onAddFolder: vi.fn(),
  onEditBuild: vi.fn(),
  onRemoveBuild: vi.fn(),
  onHost: vi.fn(),
  onJoin: vi.fn(),
  onJoinCode: vi.fn(),
  onMissingGame: vi.fn(),
  onFixBuild: vi.fn(),
  onRequest: vi.fn(),
  onCopyCode: vi.fn(),
  ...extra,
});

describe("ModsView", () => {
  afterEach(() => {
    cleanup();
    localStorage.clear();
  });

  it("asks for a build when there is none", () => {
    const p = props({ builds: [], running: false, status: null });
    const { getByText } = render(<ModsView {...p} />);
    expect(getByText(Messages.noBuilds())).toBeTruthy();
    fireEvent.click(getByText(Messages.addBuild()));
    expect(p.onAddBuild).toHaveBeenCalled();
  });

  it("creates a room with the picked game; one code box joins by code", () => {
    const p = props({ builds: [minus], running: false, status: null }, { onCreate: vi.fn(), onPlay: vi.fn() });
    const { getByTestId, getAllByLabelText } = render(<ModsView {...p} />);
    // The only game is the picked one: its name is the panel's.
    expect(within(getByTestId("game-panel")).getByText(minus.name)).toBeTruthy();
    fireEvent.click(getByTestId("game-create"));
    expect(p.onCreate).toHaveBeenCalledWith(expect.objectContaining({ build: minus }), true);
    fireEvent.click(getByTestId("game-play"));
    expect(p.onPlay).toHaveBeenCalledWith(expect.objectContaining({ build: minus }));
    // One box, by the public rooms (not one per game).
    const boxes = getAllByLabelText(Messages.roomCode());
    expect(boxes).toHaveLength(1);
    fireEvent.change(boxes[0], { target: { value: "kfqb" } });
    fireEvent.keyDown(boxes[0], { key: "Enter" });
    expect(p.onJoinCode).toHaveBeenCalledWith("KFQB");
  });

  it("creates the next room the way the last one was left, public or private", () => {
    localStorage.setItem("MODS_HOST_PUBLIC", "false");
    const p = props({ builds: [minus], running: false, status: null }, { onCreate: vi.fn() });
    const { getByTestId } = render(<ModsView {...p} />);
    fireEvent.click(getByTestId("game-create"));
    expect(p.onCreate).toHaveBeenCalledWith(expect.objectContaining({ build: minus }), false);
  });

  it("sets Create room public or private with the switch in the rooms' bar, and Play does not read it", () => {
    localStorage.setItem("MODS_HOST_PUBLIC", "true");
    const p = props({ builds: [minus], running: false, status: null }, { onCreate: vi.fn(), onPlay: vi.fn() });
    const { getByTestId, getByText } = render(<ModsView {...p} />);
    expect(getByText(Messages.publicRooms())).toBeTruthy();
    const toggle = getByTestId("create-public").querySelector("input") as HTMLInputElement;
    expect(toggle.checked).toBe(true);
    fireEvent.click(toggle);
    expect(toggle.checked).toBe(false);
    expect(localStorage.getItem("MODS_HOST_PUBLIC")).toBe("false");
    fireEvent.click(getByTestId("game-create"));
    expect(p.onCreate).toHaveBeenCalledWith(expect.objectContaining({ build: minus }), false);
    fireEvent.click(getByTestId("game-play"));
    expect(p.onPlay).toHaveBeenCalledWith(expect.objectContaining({ build: minus }));
    expect((p.onPlay as ReturnType<typeof vi.fn>).mock.calls[0]).toHaveLength(1);
  });

  it("picks a game from the sidebar, and remembers the pick", () => {
    const p = props({ builds: [minus, nsmbw], running: false, status: null });
    const first = render(<ModsView {...p} />);
    expect(first.getByTestId("game-panel").getAttribute("data-game")).toBe("game:minus");
    fireEvent.click(within(first.getByTestId("games-rail")).getByText(nsmbw.name));
    expect(first.getByTestId("game-panel").getAttribute("data-game")).toBe("game:nsmbw");
    first.unmount();
    const again = render(<ModsView {...p} />);
    expect(again.getByTestId("game-panel").getAttribute("data-game")).toBe("game:nsmbw");
  });

  it("keeps starred games first, whatever the order, and orders the rest three ways", () => {
    const a: ModBuild = { ...nsmbw, id: "a", name: "Alpha" };
    const z: ModBuild = { ...nsmbw, id: "z", name: "Zulu", hash: "f".repeat(64) };
    const rooms = [{ code: "ZZZZ", build: { hash: z.hash!, name: z.name }, hostName: "Dee", players: 3, open: 4 }];
    const p = props({ builds: [minus, a, z], running: false, status: null }, { publicRooms: { kind: "ready", rooms } });
    const { getByTestId, getByLabelText } = render(<ModsView {...p} />);
    const names = () =>
      Array.from(getByTestId("games-rail").querySelectorAll("[data-game]")).map((e) => e.getAttribute("data-game"));
    // By player count: the game with a room first; the others as they were.
    expect(names()).toEqual(["game:z", "game:minus", "game:a"]);
    expect(within(getByTestId("games-rail")).getByTestId("game-count").textContent).toBe("3");
    fireEvent.click(getByLabelText(Messages.orderName()));
    expect(names()).toEqual(["game:a", "game:minus", "game:z"]);
    // A star pins a game above the order.
    const stars = getByTestId("games-rail").querySelectorAll("[data-testid=game-star]");
    fireEvent.click(stars[2]);
    expect(names()).toEqual(["game:z", "game:a", "game:minus"]);
    // Most recent: the game last played from here.
    fireEvent.click(getByLabelText(Messages.orderRecent()));
    fireEvent.click(within(getByTestId("games-rail")).getByText(minus.name));
    fireEvent.click(getByTestId("game-play"));
    expect(names()).toEqual(["game:z", "game:minus", "game:a"]);
  });

  it("lists a catalog game that is not here with its players and its download, and Download asks for it", () => {
    const entry = {
      game: {
        id: "rex",
        name: "REX",
        release: "0.5",
        disc: "RSBE01",
        launcher: { name: "REX.elf", url: "https://s/l", bytes: 1, sha256: "a".repeat(64) },
        card: {
          bytes: 1,
          root: "c".repeat(64),
          packedBytes: 2 * 1024 ** 3,
          index: { url: "https://s/i", bytes: 1, sha256: "b".repeat(64) },
          parts: [{ url: "https://s/p", bytes: 2 * 1024 ** 3 }],
        },
      },
      status: "notInstalled" as const,
    };
    const rooms = [
      {
        code: "REXR",
        build: { hash: "9".repeat(64), name: "REX 0.5", disc: "d".repeat(40), discLabel: "RSBE01", sd: "c".repeat(64) },
        hostName: "Dee",
        players: 2,
        open: 4,
      },
    ];
    const p = props(
      { builds: [minus], running: false, status: null },
      {
        games: { catalog: "ready", coversUrl: "https://s/covers/", games: [entry], job: null, error: null },
        publicRooms: { kind: "ready", rooms },
        onPlay: vi.fn(),
        onDownload: vi.fn(),
        onInstallAndJoin: vi.fn(),
      },
    );
    const { getByTestId, getByText, queryByTestId } = render(<ModsView {...p} />);
    const row = getByTestId("games-rail").querySelector('[data-game="catalog:rex"]') as HTMLElement;
    // How many play it shows though it is not downloaded, and what the download is.
    expect(within(row).getByTestId("game-count").textContent).toBe("2");
    expect(within(row).getByText("2.0 GB")).toBeTruthy();
    fireEvent.click(row);
    expect(getByTestId("game-status").textContent).toBe("2.0 GB");
    // Download in Play's place: the download alone, no search.
    expect(queryByTestId("game-play")).toBeNull();
    expect(getByTestId("game-download-button").textContent).toBe(Messages.download());
    fireEvent.click(getByTestId("game-download-button"));
    expect(p.onDownload).toHaveBeenCalledWith(expect.objectContaining({ key: "catalog:rex", entry }));
    expect(p.onPlay).not.toHaveBeenCalled();
    // Its room is not greyed out: Join downloads the game first.
    fireEvent.click(getByText("Dee's room"));
    expect(p.onInstallAndJoin).toHaveBeenCalledWith(rooms[0], entry);
    expect(p.onMissingGame).not.toHaveBeenCalled();
    cleanup();

    // A new player has Project+ alone on that disc: the room still downloads its own game, and is never joined
    // with Project+ and the host's card.
    const pplus: ModBuild = {
      ...minus,
      id: "pplus",
      name: "Project+ v3.2.1",
      builtIn: true,
      parts: { disc: "d".repeat(40), launcher: "l".repeat(64), sd: true, sdCard: "p".repeat(64) },
    };
    const q = props(
      { builds: [pplus], running: false, status: null },
      {
        games: { catalog: "ready", coversUrl: "https://s/covers/", games: [entry], job: null, error: null },
        publicRooms: { kind: "ready", rooms },
        onInstallAndJoin: vi.fn(),
      },
    );
    const fresh = render(<ModsView {...q} />);
    expect(fresh.queryByText(Messages.joinsWith())).toBeNull();
    fireEvent.click(fresh.getByText("Dee's room"));
    expect(q.onInstallAndJoin).toHaveBeenCalledWith(rooms[0], entry);
    expect(q.onJoin).not.toHaveBeenCalled();
  });

  it("shows a download in the panel, with Cancel, and keeps Download off meanwhile", () => {
    const entry = {
      game: {
        id: "rex",
        name: "REX",
        release: "0.5",
        disc: "RSBE01",
        launcher: { name: "REX.elf", url: "https://s/l", bytes: 1, sha256: "a".repeat(64) },
        card: {
          bytes: 1,
          packedBytes: 1,
          index: { url: "https://s/i", bytes: 1, sha256: "b".repeat(64) },
          parts: [{ url: "https://s/p", bytes: 1 }],
        },
      },
      status: "notInstalled" as const,
    };
    const job = { id: "rex", phase: "download" as const, done: 512 * 1024 ** 2, total: 2 * 1024 ** 3 };
    const p = props(
      { builds: [], running: false, status: null },
      {
        games: { catalog: "ready", coversUrl: "https://s/covers/", games: [entry], job, error: null },
        onCancelDownload: vi.fn(),
      },
    );
    const { getByTestId } = render(<ModsView {...p} />);
    expect(within(getByTestId("game-download")).getByText(Messages.downloadingGame("512 MB", "2.0 GB"))).toBeTruthy();
    expect((getByTestId("game-download-button") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(getByTestId("game-download")).getByText(Messages.cancel()));
    expect(p.onCancelDownload).toHaveBeenCalled();
  });

  it("deletes a downloaded game from its right click, after a yes", () => {
    const rex: ModBuild = {
      ...minus,
      id: "rex",
      name: "REX 0.5",
      builtIn: true,
      catalogId: "rex",
      catalogRelease: "0.5",
    };
    const p = props(
      { builds: [rex, nsmbw], running: false, status: null },
      { onDeleteGame: vi.fn(), onOpenGameFolder: vi.fn() },
    );
    const { getByTestId, getByText, queryByText } = render(<ModsView {...p} />);
    const row = (key: string) => getByTestId("games-rail").querySelector(`[data-game="${key}"]`) as HTMLElement;
    fireEvent.contextMenu(row("catalog:rex"));
    fireEvent.click(getByText(Messages.openGameFolder()));
    expect(p.onOpenGameFolder).toHaveBeenCalledWith(expect.objectContaining({ build: rex }));
    fireEvent.contextMenu(row("catalog:rex"));
    fireEvent.click(getByText(Messages.deleteLocally()));
    // "Delete REX 0.5?" No leaves it; Yes deletes.
    expect(getByText(Messages.deleteGameTitle("REX 0.5"))).toBeTruthy();
    fireEvent.click(getByText(Messages.no()));
    expect(p.onDeleteGame).not.toHaveBeenCalled();
    fireEvent.contextMenu(row("catalog:rex"));
    fireEvent.click(getByText(Messages.deleteLocally()));
    fireEvent.click(getByText(Messages.yes()));
    expect(p.onDeleteGame).toHaveBeenCalledWith(expect.objectContaining({ build: rex }));
    // A game the player added has Remove (off the list), not Delete locally.
    fireEvent.contextMenu(row("game:nsmbw"));
    expect(queryByText(Messages.deleteLocally())).toBeNull();
    fireEvent.click(getByText(Messages.remove()));
    expect(p.onRemoveBuild).toHaveBeenCalledWith(nsmbw);
  });

  it("ends a game's right click with its disc's hash, in grey and not an item", () => {
    const disc = "1a2b3c4d" + "0".repeat(32);
    const rex: ModBuild = {
      ...minus,
      id: "rex",
      name: "REX",
      gameId: "RSBE01",
      parts: { disc, launcher: null, sd: true },
    };
    const mkw: ModBuild = { ...nsmbw, id: "mkw", parts: { disc: "9".repeat(40), launcher: null, sd: false } };
    const { getByTestId, queryByTestId } = render(
      <ModsView {...props({ builds: [rex, mkw, nsmbw], running: false, status: null })} />,
    );
    const row = (key: string) => getByTestId("games-rail").querySelector(`[data-game="${key}"]`) as HTMLElement;
    fireEvent.contextMenu(row("game:rex"));
    const hash = getByTestId("game-disc-hash");
    // As the room's row says it, so the two can be compared.
    expect(hash.textContent).toBe(Messages.partHash("Brawl", disc));
    expect(hash.getAttribute("role")).toBeNull();
    expect(hash.hasAttribute("tabindex")).toBe(false);
    // After the items, a line between.
    expect(hash.previousElementSibling?.tagName).toBe("HR");
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    fireEvent.contextMenu(row("game:mkw"));
    expect(getByTestId("game-disc-hash").textContent).toBe(Messages.partHash("Disc", "9".repeat(40)));
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    // Not hashed yet: no hash, no line.
    fireEvent.contextMenu(row("game:nsmbw"));
    expect(queryByTestId("game-disc-hash")).toBeNull();
  });

  it("plays any game offline from its right click, a catalog game not downloaded too, and not while one runs", () => {
    const entry = {
      game: {
        id: "rex",
        name: "REX",
        release: "0.5",
        disc: "RSBE01",
        launcher: { name: "REX.elf", url: "https://s/l", bytes: 1, sha256: "a".repeat(64) },
        card: {
          bytes: 1,
          packedBytes: 1,
          index: { url: "https://s/i", bytes: 1, sha256: "b".repeat(64) },
          parts: [{ url: "https://s/p", bytes: 1 }],
        },
      },
      status: "notInstalled" as const,
    };
    const p = props(
      { builds: [nsmbw], running: false, status: null },
      {
        games: { catalog: "ready", coversUrl: "https://s/covers/", games: [entry], job: null, error: null },
        onPlayOffline: vi.fn(),
      },
    );
    const { getByTestId, queryByTestId, rerender } = render(<ModsView {...p} />);
    const row = (key: string) => getByTestId("games-rail").querySelector(`[data-game="${key}"]`) as HTMLElement;
    fireEvent.contextMenu(row("game:nsmbw"));
    fireEvent.click(getByTestId("game-play-offline"));
    expect(p.onPlayOffline).toHaveBeenCalledWith(expect.objectContaining({ build: nsmbw }));
    fireEvent.contextMenu(row("catalog:rex"));
    fireEvent.click(getByTestId("game-play-offline"));
    expect(p.onPlayOffline).toHaveBeenLastCalledWith(expect.objectContaining({ key: "catalog:rex" }));
    // A game running (a room, or one offline): the item is there, greyed.
    rerender(<ModsView {...p} state={{ ...p.state!, running: true, offline: true, runningBuildId: nsmbw.id }} />);
    fireEvent.contextMenu(row("game:nsmbw"));
    expect(getByTestId("game-play-offline").getAttribute("aria-disabled")).toBe("true");
    // Offline there is no room to show.
    expect(queryByTestId("mods-room-panel")).toBeNull();
  });

  it("folds the sidebar to the games' pictures, with how many play each", () => {
    const rooms = [
      { code: "MMMM", build: { hash: minus.hash!, name: minus.name }, hostName: "Dee", players: 2, open: 4 },
    ];
    const p = props({ builds: [minus], running: false, status: null }, { publicRooms: { kind: "ready", rooms } });
    const { getByTestId } = render(<ModsView {...p} />);
    expect(getByTestId("games-rail").getAttribute("data-open")).toBe("true");
    fireEvent.click(getByTestId("games-rail-toggle"));
    const rail = getByTestId("games-rail");
    expect(rail.getAttribute("data-open")).toBe("false");
    // No names; the count is in the picture's corner; the two Add buttons are icons with their names as labels.
    expect(within(rail).queryByText(minus.name)).toBeNull();
    expect(rail.querySelector('[data-game="game:minus"]')!.textContent).toBe("2");
    fireEvent.click(within(rail).getByLabelText(Messages.addBuild()));
    expect(p.onAddBuild).toHaveBeenCalled();
  });

  it("edits the picked game from its pencil", () => {
    const p = props({ builds: [minus], running: false, status: null });
    const { getByLabelText } = render(<ModsView {...p} />);
    fireEvent.click(getByLabelText(Messages.edit()));
    expect(p.onEditBuild).toHaveBeenCalledWith(minus);
  });

  it("shows hashing progress and keeps the game's buttons off meanwhile", () => {
    const p = props(
      { builds: [{ ...minus, hash: null }], running: false, status: null },
      { hashProgress: { minus: 0.42 } },
    );
    const { getByText, getByTestId } = render(<ModsView {...p} />);
    expect(getByText(Messages.checking(42))).toBeTruthy();
    expect((getByTestId("game-create") as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId("game-play") as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows a check whose share is not known (DolphinTool on a compressed disc) without a percentage", () => {
    const p = props(
      { builds: [{ ...minus, hash: null }], running: false, status: null },
      { hashProgress: { minus: null } },
    );
    const { getByText, getByRole, getByTestId } = render(<ModsView {...p} />);
    expect(getByText(Messages.checkingDisc())).toBeTruthy();
    expect(getByRole("progressbar").getAttribute("aria-valuenow")).toBeNull();
    expect((getByTestId("game-create") as HTMLButtonElement).disabled).toBe(true);
  });

  it("keeps Host's label while Host waits for the check, and the bar shows it", () => {
    const p = props(
      { builds: [{ ...minus, hash: null }], running: false, status: null },
      { hashProgress: { minus: 0.1 }, startingBuildId: "minus" },
    );
    const { getByText, queryByText } = render(<ModsView {...p} />);
    expect(getByText(Messages.checking(10))).toBeTruthy();
    expect(queryByText(Messages.opening())).toBeNull();
  });

  it("shows the room to its host, with a kick for the other player and an open slot to close", () => {
    const p = props({ builds: [minus], running: true, status: room(1) });
    const { getByText, getAllByText, getByTestId } = render(<ModsView {...p} />);
    // Not named: the host's room, and its code (a click copies it).
    expect(getByTestId("room-name").textContent).toBe("Ann's room");
    fireEvent.click(getByText("KFQB"));
    expect(p.onCopyCode).toHaveBeenCalledWith("KFQB");
    expect(getByText("Bob")).toBeTruthy();
    expect(getByText(Messages.ping(41.6))).toBeTruthy();
    fireEvent.click(getByText(Messages.kick()));
    expect(p.onRequest).toHaveBeenCalledWith({ op: "kick", slot: 2 });
    fireEvent.click(getAllByText(Messages.closeSlot())[0]);
    expect(p.onRequest).toHaveBeenCalledWith({ op: "slot", slot: 3, open: false });
    fireEvent.click(getByText(Messages.leave()));
    expect(p.onRequest).toHaveBeenCalledWith({ op: "leave" });
    // Create room and Play are off while Dolphin runs a room.
    expect((getByTestId("game-create") as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId("game-play") as HTMLButtonElement).disabled).toBe(true);
  });

  it("moves the room's public switch at the click, before the room file says it", () => {
    vi.useFakeTimers();
    try {
      const p = props({ builds: [minus], running: true, status: room(1) });
      const { getAllByRole, rerender } = render(<ModsView {...p} />);
      // The room's switch comes first (the game rows' are for the next Host). Its label says
      // which the room is: "Private" off, "Public" on (bug report #282).
      const toggle = () => getAllByRole("checkbox")[0] as HTMLInputElement;
      const label = () =>
        Array.from(toggle().closest("label")?.querySelectorAll("span[aria-hidden='false']") ?? [])
          .map((e) => e.textContent)
          .join("");
      expect(toggle().checked).toBe(false);
      expect(label()).toBe(Messages.privateRoom());
      fireEvent.click(toggle());
      expect(p.onRequest).toHaveBeenCalledWith({ op: "public", public: true });
      expect(toggle().checked).toBe(true);
      expect(label()).toBe(Messages.publicRoom());
      // The room file agrees: it is the room's value from then on.
      const on = room(1);
      on.room!.public = true;
      rerender(<ModsView {...p} state={{ ...p.state!, status: on }} />);
      expect(toggle().checked).toBe(true);
      // A click the room never takes (refused, lost) goes back after a while.
      fireEvent.click(toggle());
      expect(toggle().checked).toBe(false);
      act(() => {
        vi.advanceTimersByTime(5000);
      });
      expect(toggle().checked).toBe(true);
      expect(label()).toBe(Messages.publicRoom());
    } finally {
      vi.useRealTimers();
    }
  });

  it("opens and closes a slot at the click, before the room file says it", () => {
    vi.useFakeTimers();
    try {
      const p = props({ builds: [minus], running: true, status: room(1) });
      const { container, rerender } = render(<ModsView {...p} />);
      const slot = (n: number) => container.querySelector(`[data-slot="${n}"]`)!;
      // Slot 3 is open, slot 4 closed: Close on 3 says "Closed" at once.
      fireEvent.click(slot(3).querySelector("button")!);
      expect(p.onRequest).toHaveBeenCalledWith({ op: "slot", slot: 3, open: false });
      expect(slot(3).textContent).toContain(Messages.closedSlot());
      expect(slot(3).textContent).toContain(Messages.openSlotAction());
      // The room file agrees: it is the room's value from then on.
      const closed = room(1);
      closed.room!.slots[2].open = false;
      rerender(<ModsView {...p} state={{ ...p.state!, status: closed }} />);
      expect(slot(3).textContent).toContain(Messages.closedSlot());
      // Open on 4, which the room never takes: back to Closed after a while.
      fireEvent.click(slot(4).querySelector("button")!);
      expect(p.onRequest).toHaveBeenCalledWith({ op: "slot", slot: 4, open: true });
      expect(slot(4).textContent).toContain(Messages.closeSlot());
      act(() => {
        vi.advanceTimersByTime(5000);
      });
      expect(slot(4).textContent).toContain(Messages.closedSlot());
    } finally {
      vi.useRealTimers();
    }
  });

  it("gives a member no host controls", () => {
    const p = props({ builds: [minus], running: true, status: room(2) });
    const { queryByText } = render(<ModsView {...p} />);
    expect(queryByText(Messages.kick())).toBeNull();
    expect(queryByText(Messages.closeSlot())).toBeNull();
  });

  it("says why the session ended", () => {
    const status = room(2);
    status.session = { phase: "error", error: "Could not join: not admitted" };
    const p = props({ builds: [minus], running: true, status });
    const { getByText } = render(<ModsView {...p} />);
    expect(getByText(Messages.sessionError("Could not join: not admitted"))).toBeTruthy();
  });
  it("has a Codes button on a game booted from its disc, with how many are on (room-codes.md)", () => {
    const withCodes: ModBuild = {
      ...nsmbw,
      codes: {
        on: [{ name: "Infinite Lives", kind: "gecko", lines: ["04354E8C 00000063"], source: "own" }],
        yours: [],
      },
    };
    const onCodes = vi.fn();
    const p = props({ builds: [withCodes, minus], running: false, status: null }, { onCodes });
    const { getByTestId, getAllByLabelText, queryAllByLabelText } = render(<ModsView {...p} />);
    const codeButtons = () => queryAllByLabelText(CodesMessages.codes()).filter((e) => e.tagName === "BUTTON");
    // The picked game is booted from its disc: its panel has the button, with how many are on.
    expect(codeButtons()).toHaveLength(1);
    expect(codeButtons()[0].textContent).toBe(CodesMessages.codesCount(1));
    fireEvent.click(getAllByLabelText(CodesMessages.codes()).filter((e) => e.tagName === "BUTTON")[0]);
    expect(onCodes).toHaveBeenCalledWith(withCodes);
    // Not for a mod's launcher (its own Gecko code handler).
    fireEvent.click(within(getByTestId("games-rail")).getByText(minus.name));
    expect(codeButtons()).toHaveLength(0);
  });

  it("shows a room's codes beside its disc, in the list and in the room", () => {
    const names = ["Infinite Lives", "Moon Jump"];
    const status = room(2);
    status.room!.build = { ...status.room!.build, codes: names };
    const p = props(
      { builds: [minus], running: true, status },
      {
        publicRooms: {
          kind: "ready",
          rooms: [
            {
              code: "PLNX",
              build: {
                hash: nsmbw.hash!,
                name: "NSMBW",
                disc: "d".repeat(40),
                discLabel: "SMNE01",
                sd: "",
                codes: names,
              },
              hostName: "Keiko",
              players: 1,
              open: 4,
            },
          ],
        },
      },
    );
    const { container } = render(<ModsView {...p} />);
    const chips = Array.from(container.querySelectorAll("span")).filter(
      (el) => el.className.includes("codesChip") && el.textContent === CodesMessages.codesCount(2),
    );
    expect(chips).toHaveLength(2);
  });

  it("lists public rooms, with Join only for a build the player has", () => {
    const other = "9".repeat(64);
    const p = props(
      { builds: [minus], running: false, status: null },
      {
        publicRooms: {
          kind: "ready",
          rooms: [
            { code: "PLNX", build: { hash: minus.hash!, name: "Brawl Minus" }, hostName: "Keiko", players: 3, open: 4 },
            { code: "QRHQ", build: { hash: other, name: "Project M" }, hostName: "Dee", players: 1, open: 2 },
          ],
        },
      },
    );
    const { getByText } = render(<ModsView {...p} />);
    const row = (name: string) => getByText(Messages.roomHost(name)).closest("button") as HTMLButtonElement;
    // The whole row joins; a room whose game the player lacks says so, and a click explains.
    expect(row("Dee").textContent).toContain(Messages.noGame());
    fireEvent.click(row("Dee"));
    expect(p.onJoin).not.toHaveBeenCalled();
    expect(p.onMissingGame).toHaveBeenCalledWith("Project M", other);
    fireEvent.click(row("Keiko"));
    expect(p.onJoin).toHaveBeenCalledWith(minus, "PLNX");
    expect(getByText(Messages.roomPlayers(3, 4))).toBeTruthy();
  });

  it("names a room's players over its count", async () => {
    // Sarah's board, 2026-12-04: "let me hover this to see the names of the people in the room".
    const p = props(
      { builds: [minus], running: false, status: null },
      {
        publicRooms: {
          kind: "ready",
          rooms: [
            {
              code: "PLNX",
              build: { hash: minus.hash!, name: "Brawl Minus" },
              hostName: "Keiko",
              players: 2,
              open: 4,
              playerNames: ["Dee", "Keiko"],
            },
          ],
        },
      },
    );
    const { getAllByTestId, findByRole } = render(<ModsView {...p} />);
    const count = getAllByTestId("room-players").find((e) => e.textContent === Messages.roomPlayers(2, 4))!;
    fireEvent.mouseOver(count);
    const tip = await findByRole("tooltip", {}, { timeout: 2000 });
    expect(tip.textContent).toContain("Dee");
    expect(tip.textContent).toContain("♛ Keiko");
  });

  it("shows a room's disc and SD card, and joins when only the card differs", () => {
    const disc = "d".repeat(40);
    const rex: ModBuild = {
      ...minus,
      id: "rex",
      name: "REX",
      gameId: "RSBE01",
      revision: 1,
      parts: { disc, launcher: null, sd: true, sdCard: "6".repeat(64) },
    };
    const card = "5".repeat(64);
    const p = props(
      { builds: [rex], running: false, status: null },
      {
        publicRooms: {
          kind: "ready",
          rooms: [
            {
              code: "SDSD",
              build: { hash: "a".repeat(64), name: "REX", disc, discLabel: "RSBE01 Rev 1", sd: card },
              hostName: "Sara",
              players: 1,
              open: 4,
            },
            {
              code: "REV2",
              build: { hash: "b".repeat(64), name: "REX", disc: "e".repeat(40), discLabel: "RSBE01 Rev 2", sd: card },
              hostName: "Joe",
              players: 1,
              open: 4,
            },
          ],
        },
      },
    );
    const { getByText } = render(<ModsView {...p} />);
    const row = (name: string) => getByText(Messages.roomHost(name)).closest("button") as HTMLButtonElement;
    // Another SD card: the room is joinable (the card is downloaded at the join).
    expect(row("Sara").textContent).toContain(Messages.partHash("Brawl", disc));
    expect(row("Sara").textContent).toContain(Messages.partHash("SD card", card));
    fireEvent.click(row("Sara"));
    expect(p.onJoin).toHaveBeenCalledWith(rex, "SDSD");
    // Its SD card's chip opens the game with that field.
    fireEvent.click(within(row("Sara")).getByText(Messages.partHash("SD card", card)));
    expect(p.onFixBuild).toHaveBeenCalledWith(rex, "sd");
    // Another disc: not joinable; the row and the disc's chip point at the disc.
    expect(row("Joe").textContent).toContain(Messages.noJoinDisc());
    fireEvent.click(row("Joe"));
    expect(p.onJoin).toHaveBeenCalledTimes(1);
    expect(p.onFixBuild).toHaveBeenLastCalledWith(rex, "disc");
  });

  it("says which game joins a room, and asks first when that is only a guess (Joins with)", async () => {
    // Sarah's board, 2026-11-01: a REX room offered as "Start Dolphin with Project+ v3.2.1".
    const disc = "d".repeat(40);
    const card = "5".repeat(64);
    const roomHash = "a".repeat(64);
    const game = (id: string, name: string, extra: Partial<ModBuild> = {}): ModBuild => ({
      ...minus,
      id,
      name,
      gameId: "RSBE01",
      hash: id.padEnd(64, "0"),
      parts: { disc, launcher: id.padEnd(64, "1"), sd: true, sdCard: id.padEnd(64, "2") },
      ...extra,
    });
    const pplus = game("pplus", "Project+ v3.2.1", { builtIn: true });
    const cobalt = game("cobalt", "Cobalt 1.34 Test");
    const rex = game("rex", "REX Release");
    const checkRoomCards = vi.fn(async (_root: string, ids: string[]) =>
      Object.fromEntries(
        ids.map((id) => [
          id,
          {
            kind: "differs" as const,
            bytes: id === "rex" ? 15 * 1024 * 1024 : 7.8 * 1024 ** 3,
            files: id === "rex" ? 58 : 12000,
            names: [],
            filesKnown: true,
          },
        ]),
      ),
    );
    const rooms: ModsViewProps["publicRooms"] = {
      kind: "ready",
      rooms: [
        {
          code: "NATH",
          build: { hash: roomHash, name: "REX Release 0½ Hotfix 1", disc, discLabel: "RSBE01", sd: card },
          hostName: "nath06",
          players: 1,
          open: 4,
        },
      ],
    };
    const p = props(
      { builds: [pplus, cobalt, rex], running: false, status: null },
      { publicRooms: rooms, checkRoomCards, onSetRoomGame: vi.fn() },
    );
    const { getByText, getByRole, queryByRole, rerender } = render(<ModsView {...p} />);
    const row = () => getByText(Messages.roomHost("nath06")).closest("button") as HTMLButtonElement;
    // The launcher's guess, shown before any click: its own games before the built-in P+.
    expect(row().textContent).toContain(`${Messages.joinsWith()} Cobalt 1.34 Test`);
    // Only a guess: Join opens the menu instead of joining.
    fireEvent.click(row());
    expect(p.onJoin).not.toHaveBeenCalled();
    const menu = getByRole("menu");
    const items = within(menu).getAllByRole("menuitem");
    expect(items.map((i) => i.getAttribute("data-build"))).toEqual(["cobalt", "rex", "pplus"]);
    expect(items[2].textContent).toContain(Messages.builtInBadge());
    // The sizes: each card against the room's, asked once.
    expect(checkRoomCards).toHaveBeenCalledWith(card, ["cobalt", "rex", "pplus"]);
    await act(async () => undefined);
    expect(items[1].textContent).toContain("15 MB");
    expect(items[1].textContent).toContain(Messages.joinWithCardSmall(58));
    expect(items[0].textContent).toContain("7.8 GB");
    // Picked (kept for the mod: the box is on), and joined.
    fireEvent.click(items[1]);
    expect(p.onSetRoomGame).toHaveBeenCalledWith(roomHash, "rex");
    expect(p.onJoin).toHaveBeenCalledWith(rex, "NATH");
    // The main process keeps the pick: the row says it, its chip the size, and Join joins at once.
    rerender(
      <ModsView
        {...props(
          { builds: [pplus, cobalt, rex], running: false, status: null, roomGames: { [roomHash]: "rex" } },
          { publicRooms: rooms, checkRoomCards, onSetRoomGame: vi.fn(), onJoin: p.onJoin },
        )}
      />,
    );
    expect(queryByRole("menu")).toBeNull();
    expect(row().textContent).toContain(`${Messages.joinsWith()} REX Release`);
    expect(row().textContent).toContain(`${Messages.partHash("SD card", card)} · 15 MB`);
    fireEvent.click(row());
    expect(p.onJoin).toHaveBeenCalledTimes(2);
    // The menu from the name changes it without joining; unticked, for this room only.
    fireEvent.click(getByText("REX Release", { selector: "[aria-haspopup]" }));
    const again = within(getByRole("menu")).getAllByRole("menuitem");
    expect(again.map((i) => i.getAttribute("data-build"))).toEqual(["rex", "cobalt", "pplus"]);
    fireEvent.click(getByRole("checkbox"));
    fireEvent.click(again[2]);
    expect(p.onJoin).toHaveBeenCalledTimes(2);
    expect(row().textContent).toContain(`${Messages.joinsWith()} Project+ v3.2.1`);
    expect(checkRoomCards).toHaveBeenCalledTimes(1);
  });

  it("names the only game that can join a room, with no menu", () => {
    const disc = "d".repeat(40);
    const rex: ModBuild = {
      ...minus,
      id: "rex",
      name: "REX",
      gameId: "RSBE01",
      parts: { disc, launcher: null, sd: true, sdCard: "6".repeat(64) },
    };
    const p = props(
      { builds: [rex], running: false, status: null },
      {
        publicRooms: {
          kind: "ready",
          rooms: [
            {
              code: "SDSD",
              build: { hash: "a".repeat(64), name: "REX", disc, discLabel: "RSBE01", sd: "5".repeat(64) },
              hostName: "Sara",
              players: 1,
              open: 4,
            },
          ],
        },
      },
    );
    const { getByText } = render(<ModsView {...p} />);
    const row = getByText(Messages.roomHost("Sara")).closest("button") as HTMLButtonElement;
    expect(row.textContent).toContain(`${Messages.joinsWith()} REX`);
    expect(row.querySelector("[aria-haspopup]")).toBeNull();
    fireEvent.click(row);
    expect(p.onJoin).toHaveBeenCalledWith(rex, "SDSD");
  });

  it("joins a room of the plain disc with the disc of a game with a card, no SD card chip", () => {
    // Sarah's board, 2026-10-30: "SD card: - x" on a plain Brawl room for a player with only P+.
    const disc = "d".repeat(40);
    const plainHash = "a".repeat(64);
    const pplus: ModBuild = {
      ...minus,
      id: "pplus",
      name: "Project+",
      builtIn: true,
      gameId: "RSBE01",
      revision: 1,
      parts: { disc, launcher: "l".repeat(64), sd: true, sdCard: "6".repeat(64) },
    };
    const p = props(
      { builds: [pplus], running: false, status: null, discAlone: { [disc]: plainHash } },
      {
        publicRooms: {
          kind: "ready",
          rooms: [
            {
              code: "PLAN",
              build: { hash: plainHash, name: "Super Smash Bros. Brawl (USA)", disc, discLabel: "RSBE01", sd: "" },
              hostName: "Strawn",
              players: 3,
              open: 4,
            },
          ],
        },
      },
    );
    const { getByText } = render(<ModsView {...p} />);
    const row = getByText(Messages.roomHost("Strawn")).closest("button") as HTMLButtonElement;
    expect(row.textContent).not.toContain(Messages.sdPart());
    expect(row.textContent).toContain(Messages.join());
    fireEvent.click(row);
    expect(p.onJoin).toHaveBeenCalledWith(pplus, "PLAN", true);
  });

  it("asks before downloading the host's SD card, and shows the download", () => {
    const status = room(2);
    status.session = {
      phase: "joining",
      sd_sync: {
        step: "ask",
        checked: 1,
        bytes: 280 * 1024 * 1024,
        files: 412,
        names: ["rex_/pf/fighter/hero/FitHero.pac"],
        eta_s: 240,
      },
    };
    const p = props({ builds: [minus], running: true, status });
    const { getByText, getByRole, rerender } = render(<ModsView {...p} />);
    // Over 50 MB: maybe another release of the mod altogether.
    expect(
      getByText(`${Messages.sdSyncBody("280 MB", 412, "4 minutes")} ${Messages.sdBigDifferenceQuestion()}`),
    ).toBeTruthy();
    expect(getByText(Messages.sdSyncWarning())).toBeTruthy();
    expect(getByText("rex_/pf/fighter/hero/FitHero.pac")).toBeTruthy();
    fireEvent.click(getByRole("button", { name: Messages.sdSyncOverwrite() }));
    expect(p.onRequest).toHaveBeenCalledWith({ op: "sd-sync", choice: "overwrite" });
    // The download, in the room.
    const downloading = room(2);
    downloading.session = {
      phase: "joining",
      sd_sync: {
        ...status.session.sd_sync!,
        step: "downloading",
        done: 70 * 1024 * 1024,
        total: 280 * 1024 * 1024,
        rate: 1.2 * 1024 * 1024,
        eta_s: 30,
      },
    };
    rerender(<ModsView {...props({ builds: [minus], running: true, status: downloading })} />);
    expect(getByText(Messages.sdSyncDownloading(25, "1.2 MB/s", "30 seconds"))).toBeTruthy();
    expect(getByText(Messages.sdBigDifference())).toBeTruthy();
  });

  it("names the game whose card an overwrite replaces, and never offers it for Brawl Online's own P+", () => {
    const status = room(2);
    status.session = {
      phase: "joining",
      sd_sync: { step: "ask", checked: 1, bytes: 280 * 1024 * 1024, files: 412, names: [], eta_s: 240 },
    };
    status.room!.build.name = "REX";
    const p = props({ builds: [minus], running: true, status, runningBuildId: "minus" });
    const { getByText, getByRole, queryByRole, rerender } = render(<ModsView {...p} />);
    expect(getByText(Messages.sdSyncGames("Brawl Minus", "REX"))).toBeTruthy();
    fireEvent.click(getByRole("button", { name: Messages.sdSyncOverwriteGame("Brawl Minus") }));
    expect(p.onRequest).toHaveBeenCalledWith({ op: "sd-sync", choice: "overwrite" });

    const pplus: ModBuild = { ...minus, id: "pplus", name: "Project+ v3.2.1", builtIn: true };
    const q = props({ builds: [pplus], running: true, status, runningBuildId: "pplus" });
    rerender(<ModsView {...q} />);
    expect(getByText(Messages.sdSyncBuiltInKept("Project+ v3.2.1"))).toBeTruthy();
    expect(queryByRole("button", { name: /overwrite/i })).toBeNull();
    fireEvent.click(getByRole("button", { name: Messages.sdSyncYes() }));
    expect(q.onRequest).toHaveBeenCalledWith({ op: "sd-sync", choice: "yes" });
  });

  it("shows Brawl Online's own P+ with its save's pencil, its rooms' counts, and Create room for a room of it", () => {
    const pplus: ModBuild = {
      ...minus,
      id: "pplus",
      name: "Project+ v3.2.1",
      builtIn: true,
      parts: { disc: "d".repeat(40), launcher: "l".repeat(64), sd: true, sdCard: "c".repeat(64) },
    };
    // Only its whole-machine rooms count, not Unranked (Sarah's board, 2026-12-02: "count only whole machine players").
    const of = { hash: pplus.hash!, name: pplus.name, disc: pplus.parts!.disc, sd: pplus.parts!.sdCard ?? "" };
    const rooms = [
      { code: "PPA1", build: of, hostName: "Dee", players: 1, open: 2 },
      { code: "PPA2", build: of, hostName: "Bo", players: 2, open: 2 },
    ];
    const p = props(
      { builds: [pplus], running: false, status: null },
      { publicRooms: { kind: "ready", rooms }, onPlay: vi.fn(), onCreate: vi.fn() },
    );
    const { getByText, getByLabelText, getByTestId, queryByText } = render(<ModsView {...p} />);
    // No words of ours under its name (Sarah's board, 2026-12-02: "we can get rid of that text").
    expect(getByTestId("game-panel").textContent).not.toMatch(/Emissary/);
    expect(getByTestId("game-status").textContent).toBe("1 in queue · 2 in game");
    // Its Play is a search of its rooms and Create room opens a room of it, as for any game.
    fireEvent.click(getByTestId("game-play"));
    expect(p.onPlay).toHaveBeenCalledWith(expect.objectContaining({ pplus: true }));
    fireEvent.click(getByTestId("game-create"));
    expect(p.onCreate).toHaveBeenCalledWith(expect.objectContaining({ pplus: true }), true);
    fireEvent.click(getByLabelText(Messages.edit()));
    expect(p.onEditBuild).toHaveBeenCalledWith(pplus);
    // Its right click has its folder, and no way to delete it.
    fireEvent.contextMenu(getByTestId("games-rail").querySelector('[data-game="game:pplus"]')!);
    expect(getByText(Messages.openGameFolder())).toBeTruthy();
    expect(queryByText(Messages.deleteLocally())).toBeNull();
    expect(queryByText(Messages.remove())).toBeNull();
  });

  it("shows the built-in Brawl with Create room, and no way to take it off the list", () => {
    const brawl: ModBuild = {
      ...nsmbw,
      id: "brawl",
      discPath: "C:/Games/Brawl.iso",
      builtIn: true,
      builtInGame: "brawl",
    };
    const p = props({ builds: [brawl], running: false, status: null });
    const { getByTestId, getByText, queryByText } = render(<ModsView {...p} />);
    expect(getByTestId("game-create")).toBeTruthy();
    fireEvent.contextMenu(getByTestId("games-rail").querySelector('[data-game="game:brawl"]')!);
    expect(getByText(Messages.openGameFolder())).toBeTruthy();
    expect(queryByText(Messages.remove())).toBeNull();
  });

  it("says nothing about versions for a small SD card difference", () => {
    const status = room(2);
    const sd_sync = {
      step: "ask" as const,
      checked: 1,
      bytes: 2 * 1024 * 1024,
      files: 31,
      names: ["rex_/pf/movie/OPMovie.thp"],
      eta_s: 3,
    };
    status.session = { phase: "joining", sd_sync };
    const { getByText, queryByText, rerender } = render(
      <ModsView {...props({ builds: [minus], running: true, status })} />,
    );
    expect(getByText(Messages.sdSyncBody("2 MB", 31, "3 seconds"))).toBeTruthy();
    expect(queryByText(Messages.sdBigDifferenceQuestion(), { exact: false })).toBeNull();
    const downloading = room(2);
    downloading.session = {
      phase: "joining",
      sd_sync: { ...sd_sync, step: "downloading", done: 1024 * 1024, total: 2 * 1024 * 1024, rate: 1024 * 1024 },
    };
    rerender(<ModsView {...props({ builds: [minus], running: true, status: downloading })} />);
    expect(queryByText(Messages.sdBigDifference(), { exact: false })).toBeNull();
  });

  it("switches the controller, folding what Dolphin has set up, and opens Configure", () => {
    const p = props({ builds: [minus], running: false, status: null });
    const { getByRole } = render(<ModsView {...p} />);
    fireEvent.mouseDown(getByRole("combobox", { name: Messages.controller() }));
    expect(p.onRefreshControllers).toHaveBeenCalled();
    const menu = within(getByRole("listbox"));
    expect(menu.getByText("Xbox controller")).toBeTruthy();
    expect(menu.getByText("Real Wii Remote")).toBeTruthy();
    fireEvent.click(menu.getByText(Messages.wiiRemote()));
    expect(p.onControllerChange).toHaveBeenCalledWith("wiimote");
    fireEvent.mouseDown(getByRole("combobox", { name: Messages.controller() }));
    fireEvent.click(within(getByRole("listbox")).getByText(Messages.configure()));
    expect(p.onConfigureControllers).toHaveBeenCalled();
    expect(p.onControllerChange).toHaveBeenCalledTimes(1);
    // Configure is not a controller: the menu still shows the one played.
    expect(getByRole("combobox", { name: Messages.controller() }).textContent).toBe(Messages.gameCube());
  });

  it("says what the player plays with in a room, and when it is missing", () => {
    const status = room(1);
    status.input = { controller: "wiimote", index: 1, device: "Bluetooth/0/Wii Remote", plugged: true, real: true };
    const p = props({ builds: [minus], running: true, status, controller: "wiimote" });
    const { getByText, rerender } = render(<ModsView {...p} />);
    expect(getByText(Messages.playingWith(Messages.realWiiRemote()))).toBeTruthy();
    status.input = { ...status.input, plugged: false };
    rerender(<ModsView {...props({ builds: [minus], running: true, status: { ...status }, controller: "wiimote" })} />);
    expect(getByText(Messages.notPluggedIn(Messages.wiiRemote()))).toBeTruthy();
  });

  it("warns that a Wii game may need a Wii Remote", () => {
    const status = room(1);
    status.room = { ...status.room!, build: { hash: nsmbw.hash!, name: nsmbw.name } };
    const p = props({ builds: [nsmbw], running: true, status });
    const { getByText } = render(<ModsView {...p} />);
    expect(getByText(Messages.gameNeedsWiiRemote())).toBeTruthy();
  });

  it("lists the player's own room among the public rooms, marked and not joinable", () => {
    const p = props(
      { builds: [minus], running: true, status: room(1) },
      {
        publicRooms: {
          kind: "ready",
          rooms: [
            { code: "KFQB", build: { hash: minus.hash!, name: "Brawl Minus" }, hostName: "Ann", players: 2, open: 3 },
          ],
        },
      },
    );
    const { container } = render(<ModsView {...p} />);
    const row = container.querySelector('button[data-room="KFQB"]') as HTMLButtonElement;
    expect(row.textContent).toContain(Messages.roomHost("Ann"));
    expect(row.textContent).toContain(Messages.yourRoomLabel());
    expect(row.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(row);
    expect(p.onJoin).not.toHaveBeenCalled();
  });

  it("lets the host name the room from its panel once the server lists it", async () => {
    const onRenameRoom = vi.fn(() => Promise.resolve());
    const yourRoom = { kind: "mods" as const, code: "KFQB", host: true, name: "REX nights" };
    // Before the server has the room: no pencil.
    const p = props({ builds: [minus], running: true, status: room(1) }, { onRenameRoom });
    const { getByTestId, queryByTestId, rerender } = render(<ModsView {...p} />);
    expect(queryByTestId("room-name-pencil")).toBeNull();
    rerender(<ModsView {...p} yourRoom={yourRoom} />);
    expect(getByTestId("room-name").textContent).toBe("REX nights");
    fireEvent.click(getByTestId("room-name-pencil"));
    fireEvent.change(getByTestId("room-name-input"), { target: { value: "REX tuesdays" } });
    await act(async () => {
      fireEvent.keyDown(getByTestId("room-name-input"), { key: "Enter" });
    });
    expect(onRenameRoom).toHaveBeenCalledWith("KFQB", "REX tuesdays");
    // A joiner sees the name without the pencil.
    const joiner = props({ builds: [minus], running: true, status: room(2) });
    rerender(<ModsView {...joiner} yourRoom={{ ...yourRoom, host: false }} />);
    expect(getByTestId("room-name").textContent).toBe("REX nights");
    expect(queryByTestId("room-name-pencil")).toBeNull();
  });

  it("shows a public room's name over its host and game", () => {
    const named = {
      code: "PLNX",
      build: { hash: minus.hash!, name: "Brawl Minus" },
      hostName: "Cy",
      players: 1,
      open: 4,
    };
    const p = props(
      { builds: [minus], running: false, status: null },
      { publicRooms: { kind: "ready", rooms: [{ ...named, name: "minus madness" }] } },
    );
    const { container } = render(<ModsView {...p} />);
    const row = container.querySelector('button[data-room="PLNX"]')!;
    expect(row.textContent).toContain("minus madness");
    expect(row.textContent).toContain("♛ Cy · Brawl Minus");
  });

  it("keeps saying why a join failed after Dolphin closed", () => {
    const p = props({ builds: [minus], running: false, status: null, lastError: "Room not found." });
    const { getByText } = render(<ModsView {...p} />);
    expect(getByText("Room not found.")).toBeTruthy();
  });

  it("closing why a join failed clears it in the launcher, so it stays closed on the next visit", () => {
    const p = props({ builds: [minus], running: false, status: null, lastError: "Room not found." });
    const { getByLabelText, queryByText } = render(<ModsView {...p} />);
    fireEvent.click(getByLabelText(Messages.dismiss()));
    expect(p.onDismissError).toHaveBeenCalledTimes(1);
    expect(queryByText("Room not found.")).toBeNull();
  });

  it("lets the host drag a player to another slot", () => {
    const p = props({ builds: [minus], running: true, status: room(1) });
    const { container } = render(<ModsView {...p} />);
    const row = (n: number) => container.querySelector(`[data-slot="${n}"]`) as HTMLElement;
    const data = { setData: vi.fn(), getData: () => "2", effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(row(2), { dataTransfer: data });
    fireEvent.dragOver(row(3), { dataTransfer: data });
    fireEvent.drop(row(3), { dataTransfer: data });
    expect(p.onRequest).toHaveBeenCalledWith({ op: "move", from: 2, to: 3 });
    // A closed, empty slot takes a player too, and a drop on its own slot moves nothing.
    fireEvent.dragStart(row(2), { dataTransfer: data });
    fireEvent.drop(row(4), { dataTransfer: data });
    expect(p.onRequest).toHaveBeenCalledWith({ op: "move", from: 2, to: 4 });
    fireEvent.dragStart(row(2), { dataTransfer: data });
    fireEvent.drop(row(2), { dataTransfer: data });
    expect(p.onRequest).toHaveBeenCalledTimes(2);
  });

  it("gives a member no dragging", () => {
    const p = props({ builds: [minus], running: true, status: room(2) });
    const { container } = render(<ModsView {...p} />);
    expect((container.querySelector('[data-slot="1"]') as HTMLElement).getAttribute("draggable")).toBe("false");
  });

  it("asks to log in for the public rooms", () => {
    const p = props({ builds: [], running: false, status: null }, { publicRooms: { kind: "logged-out" } });
    const { getByText } = render(<ModsView {...p} />);
    fireEvent.click(getByText(Messages.logIn()));
    expect(p.onLogIn).toHaveBeenCalled();
  });
});

describe("the games sidebar's place", () => {
  it("is beside the rooms only while Play still fits on the picked game's name's line", () => {
    // The panel's line without Play is 288 px, the gap to the sidebar 14.
    const play = 150;
    const rail = 244;
    expect(railFitsBeside(288 + play + 14 + rail, play, rail)).toBe(true);
    expect(railFitsBeside(288 + play + 14 + rail - 1, play, rail)).toBe(false);
    // Wider counts under Play (another theme's font, Brawlback's switch beside them) need a wider page.
    expect(railFitsBeside(288 + play + 14 + rail, play + 40, rail)).toBe(false);
    // The window's usual size, both of the launcher's own columns open: about 717 px of page, room for both.
    expect(railFitsBeside(717, play, rail)).toBe(true);
  });
});

describe("ModsView with Brawlback's rooms", () => {
  afterEach(cleanup);

  it("has Brawlback's rooms under our own public rooms, and only for a player who connected Brawlback", () => {
    const brawlback = (status: string) =>
      ({
        state: {
          status,
          folder: "",
          account: status === "ready" ? { id: "a", name: "Ann", avatarUrl: null } : null,
          dolphin: { installed: null, latest: null },
          cardReady: false,
          cardBytes: 0,
          disc: { status: "unknown", md5: null },
          job: null,
          enabled: true,
          connection: "off",
          online: null,
          queue: "idle",
          match: null,
          rooms: [],
          room: null,
          error: null,
        },
        onConnect: vi.fn(),
        onCancelConnect: vi.fn(),
        onSetUp: vi.fn(),
        onJoin: vi.fn(),
        onLeave: vi.fn(),
        onCancelJob: vi.fn(),
      } as unknown as NonNullable<ModsViewProps["brawlback"]>);
    const state = { builds: [minus], running: false, status: null };
    const { getByTestId, getByText, container, rerender } = render(
      <ModsView {...props(state, { brawlback: brawlback("ready") })} />,
    );
    const section = getByTestId("brawlback-rooms");
    const ours = getByText(Messages.publicRooms()).closest("section")!;
    expect(ours.parentElement).toBe(section.parentElement);
    expect(ours.compareDocumentPosition(section) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Not connected: nothing of Brawlback on this page (Settings > Add-ons and Home have the way in).
    rerender(<ModsView {...props(state, { brawlback: brawlback("signedOut") })} />);
    expect(container.querySelector("[data-testid=brawlback-rooms]")).toBeNull();
    rerender(<ModsView {...props(state)} />);
    expect(container.querySelector("[data-testid=brawlback-rooms]")).toBeNull();
  });
});
