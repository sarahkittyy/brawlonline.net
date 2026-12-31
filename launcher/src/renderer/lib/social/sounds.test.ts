import { afterEach, describe, expect, it, vi } from "vitest";

import { playSound } from "./sounds";
import { useSocial } from "./use_social";

vi.mock("@/lib/hooks/use_settings", () => ({
  useSettingsStore: { getState: () => ({ settings: { notificationSounds: true, notificationVolume: 40 } }) },
}));
vi.mock("@/styles/game_theme", () => ({
  assetUrl: (file: string) => `game-asset://cache/${file}`,
  useGameAssets: {
    getState: () => ({ state: { manifest: { sounds: { invite: { file: "sounds/invite.wav" } } } } }),
  },
}));

const URL = "game-asset://cache/sounds/invite.wav";

describe("playSound", () => {
  const inPage = vi.fn(async () => undefined);
  const inLauncher = vi.fn(async (_url: string, _volume: number) => true);

  const setUp = (isWindows: boolean) => {
    vi.stubGlobal("launcher", { bootstrap: { isWindows }, common: { playSound: inLauncher } });
    vi.stubGlobal(
      "Audio",
      class {
        play = inPage;
      },
    );
  };

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  it("plays in the launcher's process on Windows", async () => {
    setUp(true);
    playSound("invite");
    await vi.waitFor(() => expect(inLauncher).toHaveBeenCalledWith(URL, 0.4));
    await new Promise((resolve) => setTimeout(resolve));
    expect(inPage).not.toHaveBeenCalled();
  });

  it("plays in the page when the launcher can't", async () => {
    setUp(true);
    inLauncher.mockResolvedValueOnce(false);
    playSound("invite");
    await vi.waitFor(() => expect(inPage).toHaveBeenCalledTimes(1));
    inLauncher.mockRejectedValueOnce(new Error("no handler"));
    playSound("invite");
    await vi.waitFor(() => expect(inPage).toHaveBeenCalledTimes(2));
  });

  it("is silent while the player is on a real Wii, but for the settings' preview", () => {
    setUp(false);
    useSocial.getState().applyChanges({ wii: true });
    playSound("invite");
    expect(inPage).not.toHaveBeenCalled();
    playSound("invite", { preview: true });
    expect(inPage).toHaveBeenCalledTimes(1);
    // The app leaves the key out once the Wii is off: the change says undefined.
    useSocial.getState().applyChanges({ wii: undefined });
    playSound("invite");
    expect(inPage).toHaveBeenCalledTimes(2);
  });

  it("plays in the page elsewhere", () => {
    setUp(false);
    playSound("invite");
    expect(inPage).toHaveBeenCalledTimes(1);
    expect(inLauncher).not.toHaveBeenCalled();
  });
});
