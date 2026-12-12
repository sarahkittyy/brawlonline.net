// How the launcher's window is drawn, for system.txt in bug reports (bug report #626, launcher 0.2.45, Linux under
// Hyprland: the window lagged and the report could not say whether Chromium drew it on the GPU, on Wayland or X11,
// or at what scale).

/** Chromium's GPU feature status (app.getGPUFeatureStatus()) on one line: `gpu_compositing enabled, ...`. */
export function describeGpuStatus(status: Record<string, unknown> | null | undefined): string {
  const entries = Object.entries(status ?? {});
  if (entries.length === 0) {
    return "unknown";
  }
  return entries
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([key, value]) => `${key} ${String(value)}`)
    .join(", ");
}

/**
 * On Linux, what the window is shown through: the session and desktop, and the Electron switches and variable that
 * pick Wayland or X11 (without them Electron 34 uses X11, through XWayland in a Wayland session).
 */
export function describeDisplaySession(env: NodeJS.ProcessEnv, switchValue: (name: string) => string): string {
  const or = (v: string | undefined) => (v ? v : "-");
  return [
    `session ${or(env.XDG_SESSION_TYPE)}`,
    `desktop ${or(env.XDG_CURRENT_DESKTOP)}`,
    `WAYLAND_DISPLAY ${env.WAYLAND_DISPLAY ? "set" : "unset"}`,
    `DISPLAY ${env.DISPLAY ? "set" : "unset"}`,
    `--ozone-platform ${or(switchValue("ozone-platform"))}`,
    `--ozone-platform-hint ${or(switchValue("ozone-platform-hint"))}`,
    `ELECTRON_OZONE_PLATFORM_HINT ${or(env.ELECTRON_OZONE_PLATFORM_HINT)}`,
  ].join(", ");
}

type DisplayLike = {
  id: number;
  size: { width: number; height: number };
  scaleFactor: number;
  displayFrequency?: number;
};

/** The screens: size in DIPs, scale and refresh rate, the window's own first. */
export function describeDisplays(displays: DisplayLike[], windowDisplay?: DisplayLike | null): string {
  if (displays.length === 0) {
    return "unknown";
  }
  const ordered = windowDisplay ? [windowDisplay, ...displays.filter((d) => d.id !== windowDisplay.id)] : displays;
  return ordered
    .map((d, i) => {
      const hz = d.displayFrequency ? ` ${Math.round(d.displayFrequency)} Hz` : "";
      const mark = windowDisplay && i === 0 ? " (the window's)" : "";
      return `${d.size.width}x${d.size.height} at ${d.scaleFactor}x${hz}${mark}`;
    })
    .join("; ");
}
