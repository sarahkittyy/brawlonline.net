import { describe, expect, it, vi } from "vitest";

describe("Pick Your Own's font list", () => {
  it("is empty rather than loading for ever when the app cannot list the fonts, and asks again next time", async () => {
    vi.resetModules();
    const launcher = window as unknown as { launcher: unknown };
    // A page newer than its app: the bridge has no listSystemFonts (the call throws).
    launcher.launcher = { common: {} };
    const { loadSystemFonts } = await import("./font_picker");
    await expect(loadSystemFonts()).resolves.toEqual([]);

    launcher.launcher = { common: { listSystemFonts: async () => Promise.reject(new Error("No handler registered")) } };
    await expect(loadSystemFonts()).resolves.toEqual([]);

    launcher.launcher = { common: { listSystemFonts: async () => ["Arial", "Georgia"] } };
    await expect(loadSystemFonts()).resolves.toEqual(["Arial", "Georgia"]);
  });
});
