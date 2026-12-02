import type { ModBuild, ModRoomStatus, ModsState } from "@dolphin/mods/types";
import { act, cleanup, fireEvent, render, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { CodesMessages } from "./codes.messages";
import { ModsMessages as Messages } from "./mods.messages";
import type { ModsViewProps } from "./mods_view";
import { ModsView } from "./mods_view";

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
  afterEach(cleanup);

  it("asks for a build when there is none", () => {
    const p = props({ builds: [], running: false, status: null });
    const { getByText } = render(<ModsView {...p} />);
    expect(getByText(Messages.noBuilds())).toBeTruthy();
    fireEvent.click(getByText(Messages.addBuild()));
    expect(p.onAddBuild).toHaveBeenCalled();
  });

  it("shows a build's short hash and hosts with it; one code box joins by code", () => {
    const p = props({ builds: [minus], running: false, status: null });
    const { getByText, getAllByLabelText } = render(<ModsView {...p} />);
    expect(getByText("3f9a1c07")).toBeTruthy();
    fireEvent.click(getByText(Messages.host()));
    expect(p.onHost).toHaveBeenCalledWith(minus, true);
    // One box, by the public rooms (not one per game).
    const boxes = getAllByLabelText(Messages.roomCode());
    expect(boxes).toHaveLength(1);
    fireEvent.change(boxes[0], { target: { value: "kfqb" } });
    fireEvent.keyDown(boxes[0], { key: "Enter" });
    expect(p.onJoinCode).toHaveBeenCalledWith("KFQB");
  });

  it("hosts private from a game's own switch, which every game shares", () => {
    localStorage.clear();
    const pplus = { ...minus, id: "pplus", name: "Project+ v3.2.1" };
    const p = props({ builds: [minus, pplus], running: false, status: null });
    const { getAllByRole, getAllByText } = render(<ModsView {...p} />);
    // One switch on each game's row, by Host (Sarah's board, 2026-11-15: "put the public/private switch back").
    const toggles = () => getAllByRole("checkbox") as HTMLInputElement[];
    expect(toggles().map((t) => t.checked)).toEqual([true, true]);
    fireEvent.click(toggles()[1]);
    // One value for every game: both say Private, and Host opens a private room.
    expect(toggles().map((t) => t.checked)).toEqual([false, false]);
    expect(getAllByText(Messages.privateRoom()).every((e) => e.getAttribute("aria-hidden") === "false")).toBe(true);
    fireEvent.click(getAllByText(Messages.host())[0]);
    expect(p.onHost).toHaveBeenCalledWith(minus, false);
    localStorage.clear();
  });

  it("edits a build from its pencil, by the trash can", () => {
    const p = props({ builds: [minus], running: false, status: null });
    const { getByLabelText } = render(<ModsView {...p} />);
    fireEvent.click(getByLabelText(Messages.edit()));
    expect(p.onEditBuild).toHaveBeenCalledWith(minus);
    fireEvent.click(getByLabelText(Messages.remove()));
    expect(p.onRemoveBuild).toHaveBeenCalledWith(minus);
  });

  it("shows hashing progress and keeps the build's buttons off meanwhile", () => {
    const p = props(
      { builds: [{ ...minus, hash: null }], running: false, status: null },
      { hashProgress: { minus: 0.42 } },
    );
    const { getByText, getByLabelText } = render(<ModsView {...p} />);
    expect(getByText(Messages.checking(42))).toBeTruthy();
    expect((getByText(Messages.host()).closest("button") as HTMLButtonElement).disabled).toBe(true);
    expect((getByLabelText(Messages.edit()) as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows a check whose share is not known (DolphinTool on a compressed disc) without a percentage", () => {
    const p = props(
      { builds: [{ ...minus, hash: null }], running: false, status: null },
      { hashProgress: { minus: null } },
    );
    const { getByText, getByRole } = render(<ModsView {...p} />);
    expect(getByText(Messages.checkingDisc())).toBeTruthy();
    expect(getByRole("progressbar").getAttribute("aria-valuenow")).toBeNull();
    expect((getByText(Messages.host()).closest("button") as HTMLButtonElement).disabled).toBe(true);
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
    // Host and join are off while Dolphin runs a room.
    expect((getByText(Messages.host()).closest("button") as HTMLButtonElement).disabled).toBe(true);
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
    const builtIn: ModBuild = { ...minus, id: "pplus", name: "Project+", builtIn: true };
    // The built-in Brawl is its disc alone: it has them.
    const brawl: ModBuild = {
      ...nsmbw,
      id: "brawl",
      name: "Super Smash Bros. Brawl (USA)",
      gameId: "RSBE01",
      builtIn: true,
      builtInGame: "brawl",
    };
    const onCodes = vi.fn();
    const p = props({ builds: [builtIn, brawl, withCodes, minus], running: false, status: null }, { onCodes });
    const { getAllByLabelText } = render(<ModsView {...p} />);
    // Not for a mod's launcher (its own Gecko code handler) nor Brawl Online's P+. (A game with none
    // on has its button greyed, inside its tooltip's span of the same label.)
    const buttons = getAllByLabelText(CodesMessages.codes()).filter((e) => e.tagName === "BUTTON");
    expect(buttons).toHaveLength(2);
    expect(buttons[1].textContent).toBe(CodesMessages.codesCount(1));
    fireEvent.click(buttons[1]);
    expect(onCodes).toHaveBeenCalledWith(withCodes);
    fireEvent.click(buttons[0]);
    expect(onCodes).toHaveBeenCalledWith(brawl);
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

  it("shows Brawl Online's own P+ with its save's pencil and no trash can", () => {
    const pplus: ModBuild = { ...minus, id: "pplus", name: "Project+ v3.2.1", builtIn: true };
    const p = props({ builds: [pplus], running: false, status: null });
    const { getByText, getByLabelText, queryByLabelText } = render(<ModsView {...p} />);
    expect(getByText(Messages.parts("Brawl.iso", Messages.builtInFiles(), null))).toBeTruthy();
    expect(queryByLabelText(Messages.remove())).toBeNull();
    fireEvent.click(getByLabelText(Messages.edit()));
    expect(p.onEditBuild).toHaveBeenCalledWith(pplus);
  });

  it("shows the built-in Brawl as its disc alone, with no trash can", () => {
    const brawl: ModBuild = {
      ...nsmbw,
      id: "brawl",
      discPath: "C:/Games/Brawl.iso",
      builtIn: true,
      builtInGame: "brawl",
    };
    const p = props({ builds: [brawl], running: false, status: null });
    const { getByText, queryByLabelText } = render(<ModsView {...p} />);
    expect(getByText(Messages.parts("Brawl.iso", null, null))).toBeTruthy();
    expect(queryByLabelText(Messages.remove())).toBeNull();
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

describe("ModsView with Brawlback's rooms", () => {
  afterEach(cleanup);

  it("has Brawlback's section under our own public rooms, and none unless told", () => {
    const brawlback = {
      state: {
        status: "signedOut",
        folder: "",
        account: null,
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
        rooms: null,
        room: null,
        error: null,
      },
      onConnect: vi.fn(),
      onCancelConnect: vi.fn(),
      onSetUp: vi.fn(),
      onJoin: vi.fn(),
      onLeave: vi.fn(),
      onCancelJob: vi.fn(),
    } as const;
    const state = { builds: [minus], running: false, status: null };
    const { getByTestId, getByText, container, rerender } = render(<ModsView {...props(state, { brawlback })} />);
    const section = getByTestId("brawlback-rooms");
    const ours = getByText(Messages.publicRooms()).closest("section")!;
    expect(ours.parentElement).toBe(section.parentElement);
    expect(ours.compareDocumentPosition(section) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    rerender(<ModsView {...props(state)} />);
    expect(container.querySelector("[data-testid=brawlback-rooms]")).toBeNull();
  });
});
