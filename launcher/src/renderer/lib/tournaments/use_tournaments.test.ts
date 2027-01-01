import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { useTournaments, useTournamentsShown } from "./use_tournaments";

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
