import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useGameAssets } from "@/styles/game_theme";

import {
  getGameCharacterIcon,
  getGameCharacterName,
  loadGameCharacterIcons,
  resetGameCharacterIcons,
  useEnsureGameCharacterIcons,
} from "./utils";

const REX = "rex-0.5";
const cloud = (card: string) => ({ "79": { file: `games/${REX}/characters/${card}/79.png`, name: "Cloud" } });

describe("the mods' character portraits", () => {
  const prevLauncher = window.launcher;
  const gameCharacterIcons = vi.fn();

  beforeEach(() => {
    vi.useFakeTimers();
    resetGameCharacterIcons();
    gameCharacterIcons.mockReset();
    window.launcher = { ...prevLauncher, gameAssets: { gameCharacterIcons } as never };
    useGameAssets.setState({
      state: {
        manifest: { extractedAt: "2026-12-22T00:00:00Z", stocks: { mario: { file: "stocks/mario.png" } } },
      } as never,
    });
  });
  afterEach(() => {
    vi.useRealTimers();
    window.launcher = prevLauncher;
    useGameAssets.setState({ state: null });
    resetGameCharacterIcons();
  });

  it("leaves Project+ as it is: its stock icons, and nothing read", async () => {
    await loadGameCharacterIcons("pplus");
    renderHook(() => useEnsureGameCharacterIcons(undefined));
    expect(gameCharacterIcons).not.toHaveBeenCalled();
    expect(getGameCharacterIcon("pplus", 0)).toBe("game-asset://cache/stocks/mario.png");
    expect(getGameCharacterName("pplus", 0)).toBe("Mario");
  });

  it("falls back to Project+'s icon and name without a card of the mod", async () => {
    gameCharacterIcons.mockResolvedValue(null);
    await loadGameCharacterIcons(REX);
    expect(getGameCharacterIcon(REX, 0)).toBe("game-asset://cache/stocks/mario.png");
    expect(getGameCharacterName(REX, 0)).toBe("Mario");
    // Cloud: Project+ has no such character.
    expect(getGameCharacterIcon(REX, 79)).toBeNull();
    expect(getGameCharacterName(REX, 79)).toBeUndefined();
  });

  it("asks once for many icons, and again later: an updated mod's portraits show without a restart", async () => {
    gameCharacterIcons.mockResolvedValue(cloud("a"));
    const shown = renderHook(() => useEnsureGameCharacterIcons(REX));
    renderHook(() => useEnsureGameCharacterIcons(REX));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(gameCharacterIcons).toHaveBeenCalledTimes(1);
    expect(getGameCharacterIcon(REX, 79)).toBe(`game-asset://cache/games/${REX}/characters/a/79.png`);
    const first = shown.result.current;

    // The same again: nothing to draw again.
    gameCharacterIcons.mockResolvedValue(cloud("a"));
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    renderHook(() => useEnsureGameCharacterIcons(REX));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(gameCharacterIcons).toHaveBeenCalledTimes(2);
    expect(shown.result.current).toBe(first);

    // Updated: the portraits stay shown while the card is read, then the new ones are.
    let answer: (icons: unknown) => void = () => undefined;
    gameCharacterIcons.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    renderHook(() => useEnsureGameCharacterIcons(REX));
    expect(getGameCharacterIcon(REX, 79)).toContain("/a/79.png");
    await act(async () => answer(cloud("b")));
    expect(shown.result.current).toEqual(cloud("b"));
    expect(getGameCharacterIcon(REX, 79)).toContain("/b/79.png");
  });
});
