import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";

import { useOwnTournaments, useTournaments, useTournamentsShown } from "./use_tournaments";

const api = vi.hoisted(() => ({ list: vi.fn(), get: vi.fn() }));
vi.mock("./api", async (original) => ({ ...(await original<object>()), tournamentApi: api }));

const list = (over: { visible?: boolean; canCreate?: boolean } = {}) => ({
  ...over,
  mine: [],
  featured: [],
  others: [],
});

describe("useTournamentsShown", () => {
  afterEach(() => useTournaments.getState().clear());

  it("hides the page until the list comes, then shows it unless the server hides tournaments", () => {
    const { result } = renderHook(() => useTournamentsShown());
    expect(result.current).toBe(false);
    act(() => useTournaments.setState({ list: list({ visible: true, canCreate: false }) }));
    expect(result.current).toBe(true);
    // `pp-admin tournament who-sees testers`, and this player is not one.
    act(() => useTournaments.setState({ list: list({ visible: false, canCreate: false }) }));
    expect(result.current).toBe(false);
    // A server from before the switches says nothing: shown.
    act(() => useTournaments.setState({ list: list() }));
    expect(result.current).toBe(true);
  });
});

describe("the Tournaments page in the sidebar", () => {
  const login = (uid: string | undefined, ready = true) =>
    act(async () =>
      useAccount.setState({
        user: uid ? ({ uid } as never) : undefined,
        userData: uid && ready ? ({ playKey: { uid } } as never) : undefined,
      }),
    );
  const sidebar = () =>
    renderHook(() => {
      useOwnTournaments();
      return useTournamentsShown();
    });
  const never = () => new Promise(() => undefined);

  beforeEach(async () => {
    localStorage.clear();
    api.list.mockReset();
    await login(undefined);
    useTournaments.getState().clear();
  });
  afterEach(() => login(undefined));

  /** A sidebar of `uid`'s that the server has answered. */
  const answered = async (uid: string, visible: boolean) => {
    api.list.mockResolvedValue(list({ visible }));
    await login(uid);
    const shown = sidebar();
    await act(async () => undefined);
    expect(shown.result.current).toBe(visible);
    return shown;
  };

  it("is there at once when the sidebar comes back from Settings", async () => {
    const { unmount } = await answered("me", true);
    unmount();
    api.list.mockImplementation(never);
    const before = useTournaments.getState().list;
    expect(sidebar().result.current).toBe(true);
    expect(useTournaments.getState().list).toBe(before);
  });

  it("is there at the launcher's next start before the server answers, for that account alone", async () => {
    const { result } = await answered("me", true);
    api.list.mockImplementation(never);
    act(() => useTournaments.getState().clear());
    expect(result.current).toBe(true);
    await login("other");
    expect(result.current).toBe(false);
    await login("me");
    expect(result.current).toBe(true);
  });

  it("stays while the account's data is not there, and nothing is asked as a stranger", async () => {
    const { result } = await answered("me", true);
    api.list.mockClear();
    await login("me", false);
    await act(() => useTournaments.getState().refreshList());
    expect(result.current).toBe(true);
    expect(api.list).not.toHaveBeenCalled();
    await login("me");
    expect(api.list).toHaveBeenCalledTimes(1);
  });

  it("goes, and is forgotten, once the server says the player is not in the beta any more", async () => {
    const { result } = await answered("me", true);
    api.list.mockResolvedValue(list({ visible: false }));
    await act(() => useTournaments.getState().refreshList());
    expect(result.current).toBe(false);
    act(() => useTournaments.getState().clear());
    expect(result.current).toBe(false);
  });
});
