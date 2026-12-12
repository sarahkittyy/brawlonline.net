import { describe, expect, it } from "vitest";

import { describeDisplays, describeDisplaySession, describeGpuStatus } from "./drawing_info";

describe("drawing_info", () => {
  it("puts Chromium's GPU status on one line, sorted", () => {
    expect(describeGpuStatus({ rasterization: "enabled", gpu_compositing: "disabled_software" })).toBe(
      "gpu_compositing disabled_software, rasterization enabled",
    );
    expect(describeGpuStatus(undefined)).toBe("unknown");
  });

  it("names the Linux session and what picks Wayland or X11", () => {
    const line = describeDisplaySession(
      { XDG_SESSION_TYPE: "wayland", XDG_CURRENT_DESKTOP: "Hyprland", WAYLAND_DISPLAY: "wayland-1", DISPLAY: ":0" },
      (name) => (name === "ozone-platform-hint" ? "auto" : ""),
    );
    expect(line).toBe(
      "session wayland, desktop Hyprland, WAYLAND_DISPLAY set, DISPLAY set, --ozone-platform -, " +
        "--ozone-platform-hint auto, ELECTRON_OZONE_PLATFORM_HINT -",
    );
  });

  it("lists the screens with the window's first", () => {
    const a = { id: 1, size: { width: 2560, height: 1440 }, scaleFactor: 1, displayFrequency: 143.9 };
    const b = { id: 2, size: { width: 1920, height: 1080 }, scaleFactor: 1.5, displayFrequency: 60 };
    expect(describeDisplays([a, b], { ...b })).toBe("1920x1080 at 1.5x 60 Hz (the window's); 2560x1440 at 1x 144 Hz");
    expect(describeDisplays([a])).toBe("2560x1440 at 1x 144 Hz");
    expect(describeDisplays([])).toBe("unknown");
  });
});
