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
  const yes = () => vi.fn().mockResolvedValue(true);

  it("downloads a mod the player hasn't from the catalog first, once they say yes", async () => {
    const ask = yes();
    expect(await ensureWatchGame(mods(false), "cobalt-1.35.2", ask)).toBe(true);
    expect(ask).toHaveBeenCalledWith("cobalt-x", expect.stringContaining("Cobalt"));
    expect(install).toHaveBeenCalledWith("cobalt-x");
  });

  it("downloads nothing and watches nothing when the player says no (bug report #886)", async () => {
    const ask = vi.fn().mockResolvedValue(false);
    expect(await ensureWatchGame(mods(false), "cobalt-1.35.2", ask)).toBe(false);
    expect(ask).toHaveBeenCalled();
    expect(install).not.toHaveBeenCalled();
  });

  it("downloads nothing for Project+, a mod the player has, or one the catalog hasn't", async () => {
    const m = mods(false);
    const ask = yes();
    expect(await ensureWatchGame(m, undefined, ask)).toBe(true);
    expect(m.hasOnlineGame).not.toHaveBeenCalled();
    expect(await ensureWatchGame(mods(true), "rex-0.5", ask)).toBe(true);
    expect(await ensureWatchGame(mods(false), "pex-1.8", ask)).toBe(true);
    expect(ask).not.toHaveBeenCalled();
    expect(install).not.toHaveBeenCalled();
  });

  it("says no when the download fails", async () => {
    install.mockRejectedValue(new Error("offline"));
    expect(await ensureWatchGame(mods(false), "rex-0.5", yes())).toBe(false);
  });
});
