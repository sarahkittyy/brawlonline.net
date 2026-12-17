import { beforeEach, describe, expect, it, vi } from "vitest";

import { ensureWatchGame } from "./watch_game";

vi.mock("@/services/notification/notification.service", () => ({
  default: () => ({ showError: vi.fn(), showSuccess: vi.fn(), showWarning: vi.fn(), showInfo: vi.fn() }),
}));

describe("watching a mod's game (card 1298)", () => {
  const install = vi.fn();
  beforeEach(() => {
    install.mockReset();
    install.mockResolvedValue({ games: [] });
    (window as any).launcher = { games: { install, getState: vi.fn().mockResolvedValue({ games: [] }) } };
  });
  const mods = (has: boolean) => ({ hasOnlineGame: vi.fn().mockResolvedValue(has) });

  it("downloads a mod the player hasn't from the catalog first", async () => {
    expect(await ensureWatchGame(mods(false), "cobalt-1.35.2")).toBe(true);
    expect(install).toHaveBeenCalledWith("cobalt-x");
  });

  it("downloads nothing for Project+, a mod the player has, or one the catalog hasn't", async () => {
    const m = mods(false);
    expect(await ensureWatchGame(m, undefined)).toBe(true);
    expect(m.hasOnlineGame).not.toHaveBeenCalled();
    expect(await ensureWatchGame(mods(true), "rex-0.5")).toBe(true);
    expect(await ensureWatchGame(mods(false), "pex-1.8")).toBe(true);
    expect(install).not.toHaveBeenCalled();
  });

  it("says no when the download fails", async () => {
    install.mockRejectedValue(new Error("offline"));
    expect(await ensureWatchGame(mods(false), "rex-0.5")).toBe(false);
  });
});
