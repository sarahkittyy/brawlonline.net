import { DolphinEventType, DolphinLaunchType } from "@dolphin/types";
import { beforeEach, describe, expect, it, vi } from "vitest";

const shown: string[] = [];
const handlers: Record<string, (event: unknown) => void> = {};

async function install() {
  vi.stubGlobal("window", { launcher: { bootstrap: { isWindows: true, isLinux: false } } });
  const { installDolphinListeners } = await import("./install_dolphin_listeners");
  installDolphinListeners({
    dolphinService: {
      onEvent: (type: string, handler: (event: unknown) => void) => {
        handlers[type] = handler;
        return () => undefined;
      },
      findMissingDlls: async () => [],
    } as never,
    notificationService: { showError: (m: string) => shown.push(m), showWarning: () => undefined } as never,
  });
}

const close = (exitCode: number | null, slowDisc?: boolean) =>
  handlers[DolphinEventType.CLOSED]({
    type: DolphinEventType.CLOSED,
    dolphinType: DolphinLaunchType.NETPLAY,
    exitCode,
    slowDisc,
  });

describe("a closed Dolphin", () => {
  beforeEach(async () => {
    shown.length = 0;
    await install();
  });

  it("names the disc image's drive when the game waited for it, whatever the exit code", () => {
    close(0xcfffffff, true);
    close(0, true);
    expect(shown).toHaveLength(2);
    expect(shown[0]).toMatch(/drive your Brawl disc image is on/);
    expect(shown[1]).toBe(shown[0]);
  });

  it("says what it said before otherwise", () => {
    close(0, undefined);
    expect(shown).toEqual([]);
    close(0xcfffffff);
    expect(shown[0]).toMatch(/stopped responding/);
  });

  it("does not blame the drive for a missing DLL", async () => {
    close(0xc0000135, true);
    await vi.waitFor(() => expect(shown).toHaveLength(1));
    expect(shown[0]).toMatch(/DLLs/);
  });
});
