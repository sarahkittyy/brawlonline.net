import type { Tournament, TournamentList, TournamentNotice } from "@accounts/tournament_types";
import { act as settle, cleanup, render, renderHook, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { BetaPopup } from "@/components/tournament_beta/beta_popup";
import { useSocial } from "@/lib/social/use_social";
import { TournamentsPage } from "@/pages/tournaments/tournaments_page";

import { closeBetaPopup, useBetaPopup } from "./beta";
import { useOpenTournament } from "./open_tournament";
import { act, onStreamOnline, onTournamentNotice, useTournament, useTournaments } from "./use_tournaments";

const api = vi.hoisted(() => ({
  get: vi.fn(async (code: string) => ({ code, now: 0, events: [], staff: [] })),
  list: vi.fn(async () => ({ visible: true, canCreate: false, mine: [], featured: [], others: [] })),
  watch: vi.fn(async () => undefined),
  unread: vi.fn(async () => ({ tournaments: [] })),
}));
vi.mock("./api", async (original) => ({ ...(await original<object>()), tournamentApi: api }));
vi.mock("@/pages/tournaments/tournament_list", () => ({ TournamentList: () => <div>the list</div> }));
vi.mock("@/pages/tournaments/tournament_view", () => ({ TournamentRoute: () => <div>the tournament</div> }));

const list = (visible: boolean) =>
  ({ visible, canCreate: false, mine: [], featured: [], others: [] } as unknown as TournamentList);
const stream = (status: "online" | "off") =>
  settle(() => useSocial.setState((s) => ({ state: { ...s.state, status } })));
const notice = (change: TournamentNotice["change"], code = "") => onTournamentNotice({ change, code, event: 0 });

beforeEach(() => {
  vi.clearAllMocks();
  closeBetaPopup();
  useTournaments.getState().clear();
  void stream("online");
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("a tournament's page", () => {
  it("says what is open and reads it when told, never by a timer", async () => {
    vi.useFakeTimers();
    const { unmount } = renderHook(() => useTournament("GKCLRV"));
    await settle(() => vi.advanceTimersByTimeAsync(10 * 60_000));
    expect(api.get).toHaveBeenCalledTimes(1);
    expect(api.watch).toHaveBeenCalledTimes(1);
    expect(api.watch).toHaveBeenCalledWith({ code: "GKCLRV" });
    // Told three times while it reads: once more after it.
    await settle(async () => {
      notice("changed", "GKCLRV");
      notice("changed", "GKCLRV");
      notice("changed", "GKCLRV");
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(api.get).toHaveBeenCalledTimes(3);
    unmount();
    await vi.advanceTimersByTimeAsync(10);
    expect(api.watch).toHaveBeenLastCalledWith({});
  });

  it("is read now and then while there is no stream, and caught up when it is back", async () => {
    vi.useFakeTimers();
    await stream("off");
    renderHook(() => useTournament("GKCLRV"));
    await settle(() => vi.advanceTimersByTimeAsync(61_000));
    expect(api.get).toHaveBeenCalledTimes(3);
    expect(api.watch).not.toHaveBeenCalled();
    await stream("online");
    await settle(async () => {
      onStreamOnline();
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(api.get).toHaveBeenCalledTimes(4);
    expect(api.watch).toHaveBeenCalledWith({ code: "GKCLRV" });
  });
});

describe("the closed beta", () => {
  let at = "";
  const Where = () => {
    at = useLocation().pathname;
    return null;
  };
  const popup = () => screen.queryByTestId("tournament-beta-popup")?.textContent ?? null;

  it("tells a player outside it about a tournament they click, and opens it for one inside", async () => {
    let open: ReturnType<typeof useOpenTournament>;
    const Link = () => {
      open = useOpenTournament();
      return null;
    };
    render(
      <MemoryRouter initialEntries={["/main/spectate"]}>
        <Link />
        <Where />
        <BetaPopup />
      </MemoryRouter>,
    );
    api.list.mockResolvedValueOnce(list(false) as never);
    await settle(() => open("GKCLRV", { event: 1, set: 3 }));
    expect(at).toBe("/main/spectate");
    expect(popup()).toBe(
      "shh!!!Tournaments is in private beta. Very boring stuff. Wanna test? File a bug report and ask :)",
    );
    settle(() => screen.getByLabelText("Close").click());
    await waitFor(() => expect(popup()).toBeNull());
    useTournaments.setState({ list: list(true) });
    await settle(() => open("GKCLRV", { event: 1, set: 3 }));
    expect(at).toBe("/main/tournaments/GKCLRV");
    expect(popup()).toBeNull();
  });

  it("closes the page of a player taken out of it, who is told nothing more", async () => {
    useTournaments.setState({ list: list(true) });
    render(
      <MemoryRouter initialEntries={["/main/tournaments"]}>
        <Routes>
          <Route path="/main/tournaments/*" element={<TournamentsPage />} />
          <Route path="*" element={null} />
        </Routes>
        <Where />
        <BetaPopup />
      </MemoryRouter>,
    );
    expect(screen.getByText("the list")).toBeTruthy();
    api.list.mockResolvedValueOnce(list(false) as never);
    await settle(async () => notice("access"));
    await waitFor(() => expect(at).toBe("/main/play"));
    expect(popup()).toContain("shh!!!");
    await settle(async () => {
      notice("changed", "GKCLRV");
      notice("started", "GKCLRV");
    });
    expect(api.get).not.toHaveBeenCalled();
  });

  it("says in a popup that a player cannot be put into a tournament, and nowhere else", async () => {
    const refused = Promise.reject(new Error("This person is not in the closed tournament beta."));
    await expect(act(refused as Promise<Tournament>)).rejects.toThrow(/^$/);
    expect(useBetaPopup.getState().popup).toBe("not-in-beta");
  });
});
