import type { RoomVisibility } from "@dolphin/hand_off_target";
import { ROOM_VISIBILITIES } from "@dolphin/hand_off_target";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { PublicRoom } from "@/services/backend/types";

import { PublicRoomsMessages as Messages } from "./public_rooms.messages";
import type { PublicRoomsState } from "./public_rooms_view";
import { PublicRoomsView } from "./public_rooms_view";
import { LOBBY_VISIBILITIES, visibilityAmong } from "./room_visibility";

const rooms: PublicRoom[] = [
  {
    code: "KFQB",
    host: "ann",
    players: 1,
    openSlots: 2,
    mode: "1v1",
    status: "waiting",
    names: ["ann"],
    joinable: true,
  },
  {
    code: "PLNX",
    host: "bob",
    players: 3,
    openSlots: 4,
    mode: "ffa",
    status: "in-game",
    names: ["bob", "cy", "dee"],
    joinable: true,
  },
  {
    code: "HBPL",
    host: "eve",
    players: 4,
    openSlots: 4,
    mode: "teams",
    status: "in-game",
    names: ["eve", "fay", "gus", "hal"],
    joinable: false,
  },
];

const view = (state: PublicRoomsState, onJoin = vi.fn(), joiningCode?: string) =>
  render(
    <PublicRoomsView state={state} joiningCode={joiningCode} onJoin={onJoin} onRetry={vi.fn()} onLogIn={vi.fn()} />,
  );

afterEach(cleanup);

describe("PublicRoomsView", () => {
  it("lists every room with its host, players, mode, status and names", () => {
    const { container } = view({ kind: "ready", online: 42, rooms });
    const rows = container.querySelectorAll("button[data-room]");
    expect(rows.length).toBe(3);
    const text = (code: string) => container.querySelector(`[data-room="${code}"]`)!.textContent;
    expect(text("KFQB")).toBe("ann's room♛ ann1v11/2WaitingJoin");
    expect(text("PLNX")).toContain("bob · cy · dee");
    expect(text("PLNX")).toContain("3/4");
    expect(text("PLNX")).toContain("In game");
    expect(text("HBPL")).toContain("Teams");
    expect(text("HBPL")).toContain("Full");
  });

  it("puts each player's flag before their name when they show one", () => {
    const flagged = [{ ...rooms[1], uids: ["u-bob", "u-cy", "u-dee"], countries: ["se", null, "jp"] }];
    const { container } = view({ kind: "ready", online: 1, rooms: flagged });
    const row = container.querySelector('[data-room="PLNX"]')!;
    expect(row.textContent).toContain("bob · cy · dee");
    const flags = Array.from(row.querySelectorAll("[title]")).map((f) => f.getAttribute("title"));
    expect(flags).toEqual(expect.arrayContaining(["Sweden", "Japan"]));
    expect(flags).not.toContain("United States");
  });

  it("marks who plays on a real Wii", () => {
    const { container } = view({
      kind: "ready",
      online: 1,
      rooms: [{ ...rooms[1], wii: [false, true, false] }, rooms[0]],
    });
    const marks = Array.from(container.querySelectorAll('[data-testid="wii-mark"]'));
    expect(marks.map((m) => m.parentElement!.textContent)).toEqual(["cy"]);
  });

  it("shows a room's name, or its host's room in grey, and crowns the host", () => {
    const named = [{ ...rooms[1], name: "chill ffa", names: ["cy", "bob", "dee"] }, rooms[0]];
    const { container } = view({ kind: "ready", online: 1, rooms: named });
    // The name's line: the friends icon of a friends-only room, then the name.
    const title = (code: string) => container.querySelector(`[data-room="${code}"] > div > div > div:last-child`)!;
    expect(title("PLNX").textContent).toBe("chill ffa");
    expect(title("KFQB").textContent).toBe("ann's room");
    expect(title("KFQB").className).toMatch(/unnamed/);
    expect(title("PLNX").className).not.toMatch(/unnamed/);
    expect(container.querySelector('[data-room="PLNX"]')!.textContent).toContain("cy · ♛ bob · dee");
  });

  it("pins the player's room first, which its host names in place", async () => {
    const onRename = vi.fn(() => Promise.resolve());
    const onJoin = vi.fn();
    const own = (host: boolean) => (
      <PublicRoomsView
        state={{ kind: "ready", online: 1, rooms }}
        onJoin={onJoin}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        yourRoom={{ kind: "pplus", code: "PLNX", host, name: null }}
        onRenameRoom={onRename}
      />
    );
    const { container, getByTestId, queryByTestId, rerender } = render(own(true));
    const first = container.querySelector("[data-room]")!;
    expect(first.getAttribute("data-room")).toBe("PLNX");
    expect(first.tagName).toBe("DIV");
    expect(first.textContent).toContain("Yours");
    fireEvent.click(first);
    expect(onJoin).not.toHaveBeenCalled();

    // Esc goes back without saving.
    fireEvent.click(getByTestId("room-name-pencil"));
    fireEvent.change(getByTestId("room-name-input"), { target: { value: "nope" } });
    fireEvent.keyDown(getByTestId("room-name-input"), { key: "Escape" });
    expect(queryByTestId("room-name-input")).toBeNull();
    expect(onRename).not.toHaveBeenCalled();

    // A click on the name opens it too, the player names stay under it; Enter saves.
    fireEvent.click(getByTestId("room-name"));
    expect(getByTestId("room-name-input")).toBeTruthy();
    expect(first.textContent).toContain("♛ bob");
    expect(first.textContent).not.toContain("Enter saves");
    fireEvent.change(getByTestId("room-name-input"), { target: { value: "  friday   doubles " } });
    await act(async () => {
      fireEvent.keyDown(getByTestId("room-name-input"), { key: "Enter" });
    });
    expect(onRename).toHaveBeenCalledWith("PLNX", "friday doubles");
    expect(queryByTestId("room-name-input")).toBeNull();

    // A member who doesn't host it has no pencil.
    rerender(own(false));
    expect(queryByTestId("room-name-pencil")).toBeNull();
    fireEvent.click(getByTestId("room-name"));
    expect(queryByTestId("room-name-input")).toBeNull();
  });

  it("keeps the box open with the text when the server refuses the name", async () => {
    const onRename = vi.fn(() => Promise.reject(new Error("Room names are at most 32 characters.")));
    const { getByTestId } = render(
      <PublicRoomsView
        state={{ kind: "ready", online: 1, rooms }}
        onJoin={vi.fn()}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        yourRoom={{ kind: "pplus", code: "KFQB", host: true, name: null }}
        onRenameRoom={onRename}
      />,
    );
    fireEvent.click(getByTestId("room-name-pencil"));
    fireEvent.change(getByTestId("room-name-input"), { target: { value: "too long" } });
    await act(async () => {
      fireEvent.keyDown(getByTestId("room-name-input"), { key: "Enter" });
    });
    expect(onRename).toHaveBeenCalledTimes(1);
    expect((getByTestId("room-name-input") as HTMLInputElement).value).toBe("too long");
  });

  it("gives an admin the pencil on every room, which renames it without joining", async () => {
    const onAdminRename = vi.fn(() => Promise.resolve());
    const onJoin = vi.fn();
    const { container, getAllByTestId, getByTestId, queryAllByTestId, rerender } = render(
      <PublicRoomsView
        state={{ kind: "ready", online: 1, rooms }}
        onJoin={onJoin}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        yourRoom={{ kind: "pplus", code: "PLNX", host: false, name: null }}
        onRenameRoom={vi.fn()}
        onAdminRenameRoom={onAdminRename}
      />,
    );
    // Every room, the one the admin is in without hosting it too; never a button inside the row's button.
    expect(getAllByTestId("room-name-pencil")).toHaveLength(rooms.length);
    const inRowButtons = container.querySelectorAll('button[data-room] [data-testid="room-name-pencil"]');
    expect(inRowButtons).toHaveLength(rooms.length - 1);
    for (const pencil of Array.from(inRowButtons)) {
      expect(pencil.tagName).toBe("SPAN");
    }
    const row = container.querySelector('[data-room="KFQB"]')!;
    fireEvent.click(row.querySelector('[data-testid="room-name-pencil"]')!);
    expect(onJoin).not.toHaveBeenCalled();
    fireEvent.click(getByTestId("room-name-input"));
    fireEvent.change(getByTestId("room-name-input"), { target: { value: "be nice" } });
    await act(async () => {
      fireEvent.keyDown(getByTestId("room-name-input"), { key: "Enter" });
    });
    expect(onAdminRename).toHaveBeenCalledWith("KFQB", "be nice");
    expect(onJoin).not.toHaveBeenCalled();

    // Not an admin: only the host's own room has one (here, none).
    rerender(
      <PublicRoomsView
        state={{ kind: "ready", online: 1, rooms }}
        onJoin={onJoin}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        yourRoom={{ kind: "pplus", code: "PLNX", host: false, name: null }}
        onRenameRoom={vi.fn()}
      />,
    );
    expect(queryAllByTestId("room-name-pencil")).toHaveLength(0);
  });

  it("joins open rooms (also in game) but not full ones", () => {
    const onJoin = vi.fn();
    const { container } = view({ kind: "ready", online: 1, rooms }, onJoin);
    for (const code of ["KFQB", "PLNX", "HBPL"]) {
      fireEvent.click(container.querySelector(`[data-room="${code}"]`)!);
    }
    expect(onJoin.mock.calls.map((c) => c[0].code)).toEqual(["KFQB", "PLNX"]);
    expect(container.querySelector('[data-room="HBPL"]')!.getAttribute("aria-disabled")).toBe("true");
  });

  it("closes a row's tooltip when the list scrolls or the mouse moves off it without a mouseleave", async () => {
    vi.useFakeTimers();
    try {
      const { container } = view({ kind: "ready", online: 1, rooms });
      const settle = () =>
        act(async () => {
          await vi.advanceTimersByTimeAsync(1000);
        });
      const full = container.querySelector('[data-room="HBPL"]')!;
      fireEvent.mouseOver(full);
      await settle();
      expect(screen.getByRole("tooltip").textContent).toBe(Messages.fullTooltip());
      fireEvent.scroll(container.querySelector("ul")!);
      await settle();
      expect(screen.queryByRole("tooltip")).toBeNull();

      fireEvent.mouseOver(full);
      await settle();
      expect(screen.getByRole("tooltip").textContent).toBe(Messages.fullTooltip());
      fireEvent.pointerMove(full);
      await settle();
      expect(screen.getByRole("tooltip").textContent).toBe(Messages.fullTooltip());
      fireEvent.pointerMove(container.querySelector('[data-room="KFQB"]')!);
      await settle();
      expect(screen.queryByRole("tooltip")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("waits for one join at a time", () => {
    const onJoin = vi.fn();
    const { container } = view({ kind: "ready", online: 1, rooms }, onJoin, "KFQB");
    fireEvent.click(container.querySelector('[data-room="PLNX"]')!);
    expect(onJoin).not.toHaveBeenCalled();
  });

  it("shows the empty, logged-out and unreachable states", () => {
    expect(view({ kind: "ready", online: 1, rooms: [] }).getByText(Messages.noRooms())).toBeTruthy();
    expect(
      view({ kind: "ready", online: 1, rooms: [] }).getAllByText(Messages.createInGamePath()).length,
    ).toBeGreaterThan(0);
    expect(
      render(
        <PublicRoomsView
          state={{ kind: "ready", online: 1, rooms: [] }}
          onJoin={vi.fn()}
          onRetry={vi.fn()}
          onLogIn={vi.fn()}
          onCreate={vi.fn()}
        />,
      ).getByText(Messages.createAbove()),
    ).toBeTruthy();
    expect(view({ kind: "logged-out" }).getByText(Messages.logIn())).toBeTruthy();
    expect(view({ kind: "unreachable" }).getByText(Messages.retry())).toBeTruthy();
  });

  const codeView = (onJoinCode: (code: string) => Promise<boolean> | void, state?: PublicRoomsState) =>
    render(
      <PublicRoomsView
        state={state ?? { kind: "ready", online: 1, rooms }}
        onJoin={vi.fn()}
        onJoinCode={onJoinCode}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        onCreate={vi.fn()}
      />,
    );

  it("joins a typed room code, uppercased, with Join or Enter, once it is a room code", async () => {
    const onJoinCode = vi.fn().mockResolvedValue(false);
    const { getByTestId } = codeView(onJoinCode);
    const box = getByTestId("room-code") as HTMLInputElement;
    const button = getByTestId("join-code") as HTMLButtonElement;
    // Join is a button all along; pressed on what isn't a room code, the box turns red instead.
    expect(button.disabled).toBe(false);

    fireEvent.change(box, { target: { value: "k f-q" } });
    expect(box.value).toBe("KFQ");
    expect(box.getAttribute("aria-invalid")).toBe("false");
    fireEvent.keyDown(box, { key: "Enter" });
    expect(onJoinCode).not.toHaveBeenCalled();
    expect(box.getAttribute("aria-invalid")).toBe("true");
    fireEvent.click(button);
    expect(onJoinCode).not.toHaveBeenCalled();

    // Four letters with a vowel (or a Y) are no room's code: red at once, no join.
    fireEvent.change(box, { target: { value: "KFQA" } });
    expect(box.getAttribute("aria-invalid")).toBe("true");
    fireEvent.click(button);
    expect(onJoinCode).not.toHaveBeenCalled();

    fireEvent.change(box, { target: { value: "kfqb" } });
    expect(box.getAttribute("aria-invalid")).toBe("false");
    await act(async () => {
      fireEvent.keyDown(box, { key: "Enter" });
    });
    await act(async () => {
      fireEvent.click(button);
    });
    expect(onJoinCode.mock.calls).toEqual([["KFQB"], ["KFQB"]]);
    // Not taken by the game: the code stays to try again.
    expect(box.value).toBe("KFQB");
  });

  it("clears the code once the game takes it", async () => {
    const { getByTestId } = codeView(vi.fn().mockResolvedValue(true));
    const box = getByTestId("room-code") as HTMLInputElement;
    fireEvent.change(box, { target: { value: "MXWW" } });
    await act(async () => {
      fireEvent.click(getByTestId("join-code"));
    });
    expect(box.value).toBe("");
  });

  it("offers the code box with the list unreachable, not logged out", () => {
    expect(codeView(vi.fn(), { kind: "unreachable" }).queryByTestId("room-code")).toBeTruthy();
    cleanup();
    expect(codeView(vi.fn(), { kind: "logged-out" }).queryByTestId("room-code")).toBeNull();
  });

  it("shows the picture of the game Create room opens in place of its +", () => {
    const create = (createArt?: React.ReactNode) =>
      render(
        <PublicRoomsView
          state={{ kind: "ready", online: 1, rooms: [] }}
          onJoin={vi.fn()}
          onRetry={vi.fn()}
          onLogIn={vi.fn()}
          onCreate={vi.fn()}
          createArt={createArt}
        />,
      ).getByTestId("create-room");
    const withArt = create(<img data-testid="cobalt-art" alt="" />);
    expect(withArt.querySelector("[data-testid=cobalt-art]")).toBeTruthy();
    expect(withArt.querySelector("[data-testid=AddRoundedIcon]")).toBeNull();
    cleanup();
    expect(create().querySelector("[data-testid=AddRoundedIcon]")).toBeTruthy();
  });

  it("with several games, the picture and arrow on Create room pick the game and only the label creates", () => {
    const onCreate = vi.fn();
    const onPick = vi.fn();
    const { getByTestId, queryByTestId, getByText } = render(
      <PublicRoomsView
        state={{ kind: "ready", online: 1, rooms: [] }}
        onJoin={vi.fn()}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        onCreate={onCreate}
        createArt={<img data-testid="cobalt-art" alt="" />}
        createPick={{
          items: [
            { key: "game:pplus", label: "Project+", art: null, sub: "Weekly v3" },
            { key: "catalog:cobalt-x", label: "Cobalt X", art: null, sub: "Cobalt 1.34 default rules" },
          ],
          picked: "catalog:cobalt-x",
          onPick,
        }}
      />,
    );
    const pickPart = getByTestId("create-room-pick");
    expect(pickPart.querySelector("[data-testid=cobalt-art]")).toBeTruthy();
    expect(queryByTestId("create-room-menu")).toBeNull();
    fireEvent.click(pickPart);
    expect(onCreate).not.toHaveBeenCalled();
    // One game per line, each with the rules its room starts with; the picked one checked.
    expect(getByText("Weekly v3")).toBeTruthy();
    expect(getByTestId("game-pick-catalog:cobalt-x").querySelector("[data-testid=CheckRoundedIcon]")).toBeTruthy();
    expect(getByTestId("game-pick-game:pplus").querySelector("[data-testid=CheckRoundedIcon]")).toBeNull();
    fireEvent.click(getByTestId("game-pick-game:pplus"));
    expect(onPick).toHaveBeenCalledWith("game:pplus");
    expect(onCreate).not.toHaveBeenCalled();
    fireEvent.click(getByTestId("create-room"));
    expect(onCreate).toHaveBeenCalledTimes(1);
  });

  it("a row of Create room's menu opens that kind of room now; only its box changes what Create room opens", () => {
    const onCreate = vi.fn();
    const onVisibility = vi.fn();
    const at = (visibility: RoomVisibility) => (
      <PublicRoomsView
        state={{ kind: "ready", online: 1, rooms: [] }}
        onJoin={vi.fn()}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        onCreate={onCreate}
        visibility={visibility}
        onVisibility={onVisibility}
      />
    );
    const { getByTestId, queryByTestId, rerender } = render(at("public"));
    const ticked = () =>
      ROOM_VISIBILITIES.filter((v) => getByTestId(`create-room-tick-${v}`).getAttribute("aria-checked") === "true");
    fireEvent.click(getByTestId("create-room"));
    expect(onCreate).toHaveBeenLastCalledWith("public");
    // A row: a room of that kind, and no other default.
    fireEvent.click(getByTestId("create-room-kind"));
    expect(ticked()).toEqual(["public"]);
    fireEvent.click(getByTestId("create-room-friends"));
    expect(onCreate).toHaveBeenLastCalledWith("friends");
    expect(onVisibility).not.toHaveBeenCalled();
    expect(onCreate).toHaveBeenCalledTimes(2);
    // Its box: the default, no room, and the menu stays.
    fireEvent.click(getByTestId("create-room-kind"));
    fireEvent.click(getByTestId("create-room-tick-invite"));
    expect(onVisibility).toHaveBeenLastCalledWith("invite");
    expect(onCreate).toHaveBeenCalledTimes(2);
    rerender(at("invite"));
    expect(ticked()).toEqual(["invite"]);
    expect(queryByTestId("visibility-icon-invite")).toBeTruthy();
    // Cleared, it is public again; Space on a row is its box.
    fireEvent.click(getByTestId("create-room-tick-invite"));
    expect(onVisibility).toHaveBeenLastCalledWith("public");
    fireEvent.keyDown(getByTestId("create-room-private"), { key: " " });
    expect(onVisibility).toHaveBeenLastCalledWith("private");
    expect(onCreate).toHaveBeenCalledTimes(2);
    fireEvent.click(getByTestId("create-room"));
    expect(onCreate).toHaveBeenLastCalledWith("invite");
  });

  it("a default the picked game's rooms can't be is private there, never public", () => {
    expect(visibilityAmong("friends", ROOM_VISIBILITIES)).toBe("friends");
    expect(visibilityAmong("friends", LOBBY_VISIBILITIES)).toBe("private");
    expect(visibilityAmong("public", LOBBY_VISIBILITIES)).toBe("public");
    expect(visibilityAmong("something else", ROOM_VISIBILITIES)).toBe("public");
  });

  it("lists the other games' rooms below a separator, with none when the ticked games have no rooms", () => {
    const codes = (c: HTMLElement) =>
      Array.from(c.querySelectorAll("ul > li")).map((li) =>
        li.getAttribute("role") === "separator" ? "|" : li.querySelector("[data-room]")?.getAttribute("data-room"),
      );
    const both = view({ kind: "ready", online: 1, rooms: [rooms[0]], others: [rooms[1], rooms[2]] });
    expect(codes(both.container)).toEqual(["KFQB", "|", "PLNX", "HBPL"]);
    cleanup();
    const onlyOthers = view({ kind: "ready", online: 1, rooms: [], others: [rooms[1]] });
    expect(codes(onlyOthers.container)).toEqual(["PLNX"]);
    expect(onlyOthers.queryByText(Messages.noRooms())).toBeNull();
    cleanup();
    // The player's own room is first even when it is another game's.
    const { container } = render(
      <PublicRoomsView
        state={{ kind: "ready", online: 1, rooms: [rooms[0]], others: [rooms[2], rooms[1]] }}
        onJoin={vi.fn()}
        onRetry={vi.fn()}
        onLogIn={vi.fn()}
        yourRoom={{ kind: "pplus", code: "PLNX", host: false, name: null }}
        roomArt={(r) => <img data-testid={`art-${r.code}`} alt="" />}
      />,
    );
    expect(codes(container).slice(1)).toEqual(["KFQB", "|", "HBPL"]);
    // Its game's picture too, as every other room has.
    expect(container.querySelector("[data-own-room] [data-testid=art-PLNX]")).toBeTruthy();
  });
});
