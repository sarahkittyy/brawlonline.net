import type { BrawlbackJoinedRoom, BrawlbackRoom, BrawlbackState } from "@dolphin/brawlback/types";
import { cleanup, fireEvent, render, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { BrawlbackRoomsViewProps } from "./brawlback_rooms_view";
import { BrawlbackRoomsView } from "./brawlback_rooms_view";

const account = { id: "1", username: "sarah", displayName: "Sarah", avatarUrl: null };

const state = (over: Partial<BrawlbackState> = {}): BrawlbackState => ({
  status: "ready",
  folder: "C:\\netplay\\brawlback",
  account,
  dolphin: { installed: { version: "v1.0.0", bytes: 247_000_000 }, latest: null },
  cardReady: true,
  cardBytes: 0,
  disc: { status: "listed", md5: "d1" },
  job: null,
  enabled: true,
  connection: "online",
  online: 37,
  queue: "idle",
  match: null,
  rooms: null,
  room: null,
  error: null,
  ...over,
});

const room = (id: string, over: Partial<BrawlbackRoom> = {}): BrawlbackRoom => ({
  id,
  name: `room ${id}`,
  game: "project-plus",
  gameName: "Project+",
  players: 2,
  maxPlayers: 4,
  locked: false,
  playable: "yes",
  ...over,
});

const rooms = [
  room("r1", { name: "friday friendlies" }),
  room("r2", { name: "Zigs' lab", players: 1, maxPlayers: 2, locked: true }),
  room("r3", { name: "vanilla ditto night", game: "brawl", gameName: "Brawl", players: 3, playable: "download" }),
  room("r4", { name: "full house", players: 4 }),
  room("r5", { name: "kart cup", game: "dolphin:RMCE01", gameName: "Mario Kart Wii", playable: "no" }),
];

const joined = (members: BrawlbackJoinedRoom["members"]): BrawlbackJoinedRoom => ({
  ...rooms[0],
  players: members.length,
  members,
});

const view = (s: BrawlbackState | null, over: Partial<BrawlbackRoomsViewProps> = {}) => {
  const props: BrawlbackRoomsViewProps = {
    state: s,
    onConnect: vi.fn(),
    onCancelConnect: vi.fn(),
    onSetUp: vi.fn(),
    onJoin: vi.fn(),
    onLeave: vi.fn(),
    onCancelJob: vi.fn(),
    ...over,
  };
  return { props, ...render(<BrawlbackRoomsView {...props} />) };
};
const row = (container: HTMLElement, id: string) => container.querySelector(`button[data-room="${id}"]`) as HTMLElement;
const button = (container: HTMLElement, text: string) =>
  Array.from(container.querySelectorAll("button")).find((b) => b.textContent === text);

describe("BrawlbackRoomsView", () => {
  afterEach(cleanup);

  it("shows no section where Brawlback has no release, or before main's state is read", () => {
    expect(view(null).container.textContent).toBe("");
    expect(view(state({ status: "unsupported" })).container.textContent).toBe("");
  });

  it("without an account: the mark, the name and Connect account, nothing else", () => {
    const { container, props, getByTestId } = view(state({ status: "signedOut", account: null }));
    expect(getByTestId("brawlback-rooms").getAttribute("data-look")).toBe("signedOut");
    expect(container.textContent).toBe("BrawlbackConnect account");
    expect(container.querySelector("[data-testid=brawlback-mark]")).toBeTruthy();
    fireEvent.click(getByTestId("brawlback-rooms-connect"));
    expect(props.onConnect).toHaveBeenCalledTimes(1);
  });

  it("while the browser is open: Connect account waits, Cancel stops it", () => {
    const { container, props, getByTestId } = view(state({ status: "signingIn", account: null }));
    expect((getByTestId("brawlback-rooms-connect") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(button(container, "Cancel")!);
    expect(props.onCancelConnect).toHaveBeenCalledTimes(1);
  });

  it("during the set-up: what runs on one line, and nothing to click (it runs by itself)", () => {
    const { container, getByTestId } = view(
      state({
        status: "needsCard",
        cardReady: false,
        job: { kind: "card", phase: "download", current: 730_000_000, total: 1_900_000_000 },
      }),
    );
    expect(getByTestId("brawlback-rooms").getAttribute("data-look")).toBe("setUp");
    expect(getByTestId("brawlback-rooms-setting-up").textContent).toBe("SD card · Downloading 730 MB / 1.9 GB");
    expect(container.querySelector("[data-testid=brawlback-rooms-set-up]")).toBeNull();
    expect(container.querySelectorAll("button").length).toBe(0);
  });

  it("a set-up that stopped says why, as the Add-ons card does, with the way there", () => {
    const stopped = (over: Partial<BrawlbackState>) => {
      const { props, getByTestId } = view(state(over));
      expect(getByTestId("brawlback-rooms-set-up").textContent).toBe("Set up");
      fireEvent.click(getByTestId("brawlback-rooms-set-up"));
      expect(props.onSetUp).toHaveBeenCalledTimes(1);
      return getByTestId("brawlback-rooms-setting-up").textContent;
    };
    expect(stopped({ status: "needsDisc", disc: { status: "none", md5: null } })).toBe(
      "Needs your Brawl disc image: choose it in Settings > Game first.",
    );
    cleanup();
    expect(stopped({ status: "discUnlisted", disc: { status: "unlisted", md5: "52" } })).toBe(
      "Your disc image is not one Brawlback's players use.",
    );
    cleanup();
    expect(stopped({ status: "needsDolphin", error: "HTTP 503" })).toBe("HTTP 503");
  });

  it("a set-up that was cancelled: Set up beside the title, nothing under them", () => {
    const { container, getByTestId } = view(
      state({ status: "needsDolphin", dolphin: { installed: null, latest: null } }),
    );
    expect(container.textContent).toBe("BrawlbackSet up");
    expect(getByTestId("brawlback-rooms").children.length).toBe(1);
  });

  it("outdated: its Dolphin's own words where the set-up would be, the rooms listed and none to join", () => {
    const { container, props, getByTestId } = view(
      state({
        status: "outdated",
        error: "Unsupported launch ticket version 1",
        rooms: rooms.map((r) => ({ ...r, playable: "setUp" as const })),
      }),
    );
    expect(getByTestId("brawlback-rooms").getAttribute("data-look")).toBe("outdated");
    expect(getByTestId("brawlback-rooms-outdated").textContent).toBe("Unsupported launch ticket version 1");
    expect(container.textContent).not.toContain("Update the launcher");
    expect(container.querySelector("[data-testid=brawlback-rooms-set-up]")).toBeNull();
    expect(container.querySelectorAll("button[data-room]").length).toBe(5);
    for (const r of rooms) {
      expect(row(container, r.id).getAttribute("aria-disabled")).toBe("true");
      fireEvent.click(row(container, r.id));
    }
    expect(props.onJoin).not.toHaveBeenCalled();
  });

  it("outdated with no rooms listed and no words from its Dolphin: the title alone", () => {
    expect(view(state({ status: "outdated" })).container.textContent).toBe("Brawlback");
  });

  it("an update: Updating Brawlback and its bar, nothing else", () => {
    const { getByTestId } = view(
      state({
        status: "needsDolphin",
        job: { kind: "update", phase: "download", current: 5_000_000, total: 25_000_000 },
      }),
    );
    expect(getByTestId("brawlback-rooms-job").textContent).toBe("Updating Brawlback");
  });

  it("rooms listed during the set-up can't be joined yet", () => {
    const { container, props } = view(
      state({ status: "needsCard", cardReady: false, rooms: [room("r1", { playable: "setUp" })] }),
    );
    expect(row(container, "r1").getAttribute("data-join")).toBe("setUp");
    expect(row(container, "r1").getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(row(container, "r1"));
    expect(props.onJoin).not.toHaveBeenCalled();
  });

  it("set up: loading until Brawlback's server answered, then our own words for no rooms", () => {
    expect(view(state()).container.textContent).toBe("BrawlbackLoading rooms…");
    cleanup();
    expect(view(state({ rooms: [] })).container.textContent).toBe("BrawlbackNo public rooms right now.");
    cleanup();
    // The switch is about Unranked's search: the rooms are listed with it off too.
    expect(view(state({ status: "off", enabled: false, rooms })).container.querySelectorAll("[data-room]").length).toBe(
      5,
    );
  });

  it("lists a room as ours are: its name, its game, its players and Join", () => {
    const { container, props } = view(state({ rooms }));
    expect(row(container, "r1").textContent).toBe("friday friendlies2/4JoinProject+");
    expect(row(container, "r1").getAttribute("aria-disabled")).toBe("false");
    expect(row(container, "r1").querySelector("[data-testid=brawlback-room-locked]")).toBeNull();
    fireEvent.click(row(container, "r1"));
    expect(props.onJoin).toHaveBeenCalledWith(rooms[0]);
  });

  it("marks a room whose game is a download away, and joins it all the same", () => {
    const { container, props } = view(state({ rooms }));
    expect(row(container, "r3").textContent).toBe("vanilla ditto night3/4JoinBrawl");
    expect(row(container, "r3").querySelector("[data-testid=brawlback-room-download]")).toBeTruthy();
    expect(row(container, "r1").querySelector("[data-testid=brawlback-room-download]")).toBeNull();
    fireEvent.click(row(container, "r3"));
    expect(props.onJoin).toHaveBeenCalledWith(rooms[2]);
  });

  it("can't join a full room, or a game this launcher can't start", () => {
    const { container, props } = view(state({ rooms }));
    expect(row(container, "r4").textContent).toBe("full house4/4FullProject+");
    expect(row(container, "r5").getAttribute("data-join")).toBe("no");
    for (const id of ["r4", "r5"]) {
      expect(row(container, id).getAttribute("aria-disabled")).toBe("true");
      fireEvent.click(row(container, id));
    }
    expect(props.onJoin).not.toHaveBeenCalled();
  });

  it("asks a locked room's password before joining", () => {
    const { container, props, baseElement } = view(state({ rooms }));
    expect(row(container, "r2").querySelector("[data-testid=brawlback-room-locked]")).toBeTruthy();
    fireEvent.click(row(container, "r2"));
    expect(props.onJoin).not.toHaveBeenCalled();
    const dialog = within(baseElement.querySelector("[role=dialog]") as HTMLElement);
    expect(dialog.getByText("Zigs' lab")).toBeTruthy();
    expect(dialog.getByLabelText("Password")).toBeTruthy();
    const join = dialog.getByTestId("brawlback-room-password-join") as HTMLButtonElement;
    expect(join.disabled).toBe(true);
    fireEvent.change(dialog.getByTestId("brawlback-room-password"), { target: { value: "hunter2" } });
    expect(join.disabled).toBe(false);
    fireEvent.click(join);
    expect(props.onJoin).toHaveBeenCalledWith(rooms[1], "hunter2");
  });

  it("the password's Cancel joins nothing", () => {
    const { container, props, baseElement } = view(state({ rooms }));
    fireEvent.click(row(container, "r2"));
    const dialog = within(baseElement.querySelector("[role=dialog]") as HTMLElement);
    fireEvent.change(dialog.getByTestId("brawlback-room-password"), { target: { value: "hunter2" } });
    fireEvent.click(dialog.getByText("Cancel"));
    expect(props.onJoin).not.toHaveBeenCalled();
  });

  it("in a room: it is on top with its members, the host's crown, you, Waiting and Leave", () => {
    const { container, props, getByTestId } = view(
      state({
        rooms,
        room: joined([
          { id: "a", name: "Zigs", host: true, me: false },
          { id: "b", name: "Sarah", host: false, me: true },
        ]),
      }),
    );
    const top = getByTestId("brawlback-room");
    expect(top.getAttribute("data-state")).toBe("in");
    expect(top.textContent).toBe("friday friendliesLeaveProject+2/4Waiting♛ZigsSarahyou");
    expect(top.querySelector("[title=host]")?.parentElement?.textContent).toBe("♛Zigs");
    expect(top.querySelectorAll("[data-me]").length).toBe(1);
    expect(top.querySelector("[data-me]")?.textContent).toBe("Sarahyou");
    fireEvent.click(button(container, "Leave")!);
    expect(props.onLeave).toHaveBeenCalledTimes(1);
  });

  it("in a room: it is not listed twice, and the others can't be joined", () => {
    const { container, props } = view(
      state({ rooms, room: joined([{ id: "b", name: "Sarah", host: true, me: true }]) }),
    );
    expect(container.querySelector('button[data-room="r1"]')).toBeNull();
    expect(row(container, "r3").getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(row(container, "r3"));
    expect(props.onJoin).not.toHaveBeenCalled();
  });

  it("in a room alone, with no other rooms: no words for an empty list", () => {
    const { container } = view(state({ rooms: [], room: joined([{ id: "b", name: "Sarah", host: true, me: true }]) }));
    expect(container.textContent).toBe("Brawlbackfriday friendliesLeaveProject+1/4Waiting♛Sarahyou");
  });

  it("joining: the room is on top until the server answers, the others wait", () => {
    const { container, getByTestId } = view(state({ rooms }), { joiningId: "r1" });
    const top = getByTestId("brawlback-room");
    expect(top.getAttribute("data-state")).toBe("joining");
    expect(top.textContent).toBe("friday friendliesProject+2/4");
    expect(button(container, "Leave")).toBeUndefined();
    expect(row(container, "r3").getAttribute("aria-disabled")).toBe("true");
  });

  it("a room's game downloading: its progress and Cancel on that room", () => {
    const job = { kind: "game", phase: "download", current: 148_000_000, total: 412_000_000 } as const;
    const { container, props, getByTestId } = view(state({ rooms, job }), { joiningId: "r3" });
    expect(getByTestId("brawlback-rooms").getAttribute("data-look")).toBe("list");
    const top = getByTestId("brawlback-room");
    expect(top.getAttribute("data-state")).toBe("downloading");
    expect(top.getAttribute("data-room")).toBe("r3");
    expect(top.textContent).toBe("vanilla ditto nightBrawl3/4Downloading 148 MB / 412 MBCancel");
    expect(container.querySelector('button[data-room="r3"]')).toBeNull();
    expect(row(container, "r1").getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(button(container, "Cancel")!);
    expect(props.onCancelJob).toHaveBeenCalledTimes(1);
  });

  it("a game's download whose room is not known here still shows, with Cancel", () => {
    const job = { kind: "game", phase: "download", current: 148_000_000, total: 412_000_000 } as const;
    const { getByTestId } = view(state({ rooms, job }));
    expect(getByTestId("brawlback-room").textContent).toBe("Downloading 148 MB / 412 MBCancel");
  });

  it("nothing can be joined while a match of Brawlback's is on", () => {
    const { container, props } = view(state({ rooms, match: { id: "m", opponents: ["Zigs"], phase: "playing" } }));
    fireEvent.click(row(container, "r1"));
    expect(props.onJoin).not.toHaveBeenCalled();
  });
});
