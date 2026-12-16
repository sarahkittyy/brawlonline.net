// What the launcher logs when its window draws slowly without freezing (bug report #626, launcher 0.2.45, Linux
// under Hyprland: "UI has gotten really laggy"). A frozen window is logged by the app (src-tauri/crates/main/src/hang_watch.rs);
// a window that keeps answering but takes long over its frames left nothing in main.log, so a report could not say
// whether the page's own work (scripts, style and layout) was slow or the drawing after it (the GPU, the compositor).
// Chromium reports every frame that took more than 50 ms (long animation frames, Chromium 123+; long tasks before);
// when they add up to a second within 10 s, one line goes to main.log at warn (which bug reports send) with the
// longest frame's parts. No line while the window lags means the page's work was quick: the time went to drawing.

/** A frame that took more than 50 ms, as logged. */
export type SlowFrame = {
  duration: number;
  /** Style and layout at the frame's end (absent from a long task). */
  styleAndLayout?: number;
  /** The frame's longest script: what started it, and its time. */
  script?: { name: string; duration: number };
};

/** How long the slow frames are added up over. */
export const SLOW_FRAMES_WINDOW_MS = 10_000;
/** Slow frames' time within a window that is logged. */
export const SLOW_FRAMES_LOG_MS = 1_000;
/** At most one line in this long; the windows left out are counted in the next line. */
export const SLOW_FRAMES_QUIET_MS = 60_000;

const ms = (n: number) => `${Math.round(n)} ms`;

/** The slow frames of one window at a time (`close` ends a window). */
export class SlowFrameTally {
  private frames: SlowFrame[] = [];
  private lastLog = -Infinity;
  private skipped = 0;

  add(frame: SlowFrame): void {
    this.frames.push(frame);
  }

  /** Forgets the window's frames (a hidden window's). */
  discard(): void {
    this.frames = [];
  }

  /** Ends a window: the line to log when its slow frames reached SLOW_FRAMES_LOG_MS (once a minute at most). */
  close(now: number, where: string): string | null {
    const frames = this.frames;
    this.frames = [];
    const total = frames.reduce((sum, f) => sum + f.duration, 0);
    if (total < SLOW_FRAMES_LOG_MS) {
      return null;
    }
    if (now - this.lastLog < SLOW_FRAMES_QUIET_MS) {
      this.skipped++;
      return null;
    }
    const longest = frames.reduce((a, b) => (b.duration > a.duration ? b : a));
    const parts = [
      longest.styleAndLayout !== undefined && `style and layout ${ms(longest.styleAndLayout)}`,
      longest.script && `script ${ms(longest.script.duration)} (${longest.script.name})`,
    ].filter(Boolean);
    const since =
      this.skipped > 0 ? `; ${this.skipped} more such ${SLOW_FRAMES_WINDOW_MS / 1000} s since the last line` : "";
    this.lastLog = now;
    this.skipped = 0;
    return (
      `The window drew slowly on ${where}: ${frames.length} frames over 50 ms in ${SLOW_FRAMES_WINDOW_MS / 1000} s ` +
      `(${ms(total)} in all), the longest ${ms(longest.duration)}${parts.length ? `: ${parts.join(", ")}` : ""}${since}`
    );
  }
}

type LoafScript = {
  duration: number;
  invoker?: string;
  sourceFunctionName?: string;
  sourceURL?: string;
};

type LoafEntry = PerformanceEntry & { styleAndLayoutStart?: number; scripts?: LoafScript[] };

/** A long animation frame (or long task) entry as a SlowFrame. */
export function slowFrameOf(entry: LoafEntry): SlowFrame {
  const frame: SlowFrame = { duration: entry.duration };
  if (typeof entry.styleAndLayoutStart === "number" && entry.styleAndLayoutStart > 0) {
    frame.styleAndLayout = Math.max(0, entry.startTime + entry.duration - entry.styleAndLayoutStart);
  }
  const script = (entry.scripts ?? []).reduce<LoafScript | undefined>(
    (a, b) => (!a || b.duration > a.duration ? b : a),
    undefined,
  );
  if (script) {
    const file = script.sourceURL?.split(/[\\/]/).pop()?.split("?")[0];
    const name = [script.invoker || script.sourceFunctionName, file].filter(Boolean).join(" in ") || "unknown";
    frame.script = { name: name.slice(0, 200), duration: script.duration };
  }
  return frame;
}

/** The page the window shows (the route after #). */
const currentPage = () => (window.location.hash || window.location.pathname || "/").replace(/\?.*$/, "");

/** Watches the window's frames and logs sustained slow drawing (see the top of this file). Returns a stop. */
export function watchSlowFrames(log: (message: string) => void): () => void {
  const types = typeof PerformanceObserver === "undefined" ? [] : PerformanceObserver.supportedEntryTypes ?? [];
  const type = types.includes("long-animation-frame")
    ? "long-animation-frame"
    : types.includes("longtask")
    ? "longtask"
    : null;
  if (!type) {
    return () => undefined;
  }
  const tally = new SlowFrameTally();
  const observer = new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) {
      tally.add(slowFrameOf(entry as LoafEntry));
    }
  });
  observer.observe({ type, buffered: false });
  const timer = setInterval(() => {
    if (document.hidden) {
      tally.discard();
      return;
    }
    const line = tally.close(Date.now(), currentPage());
    if (line) {
      log(line);
    }
  }, SLOW_FRAMES_WINDOW_MS);
  return () => {
    clearInterval(timer);
    observer.disconnect();
  };
}
