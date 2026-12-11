// What the launcher logs when its window freezes (bug report #602, launcher 0.2.43, Windows 11: a player's window
// stopped updating a few minutes after each start and they restarted it, and main.log said nothing). Chromium tells
// the main process when the page stops answering input and again when it answers; the page's running JavaScript stack
// is read then (Electron's collectJavaScriptCallStack: the page must be served with the Document-Policy header below
// and the feature switched on before the app is ready). A crashed page or GPU process, and the main process itself not
// running its timers, are logged too. Everything goes to main.log at warn, which bug reports send.

/** The Chromium feature that lets the main process read a frozen page's JavaScript stack. */
export const JS_CALL_STACKS_FEATURE = "DocumentPolicyIncludeJSCallStacksInCrashReports";

/** The header the page's document is served with so its stack can be read (app_scheme.ts). */
export const JS_CALL_STACKS_POLICY: readonly [string, string] = [
  "Document-Policy",
  "include-js-call-stacks-in-crash-reports",
];

/** How long the page's stack is waited for: none comes while no script runs (a hang in layout, paint or the GPU). */
export const STACK_WAIT_MS = 10_000;

/** The longest stack line logged. */
const STACK_MAX_CHARS = 4000;

type Log = (message: string) => void;

type Listener = (...args: any[]) => void;

export type WatchedContents = {
  on(event: "unresponsive" | "responsive" | "render-process-gone", listener: Listener): unknown;
  mainFrame?: { collectJavaScriptCallStack?: () => Promise<string | void> } | null;
};

export type WatchedWindow = {
  webContents: WatchedContents;
  isVisible(): boolean;
  isMinimized(): boolean;
  isFocused(): boolean;
};

export type GoneDetails = { reason: string; exitCode: number; type?: string; name?: string };

/** The page process's running JavaScript, "" when none ran within `waitMs`, null when it can't be read. */
export async function pageStack(contents: WatchedContents, waitMs = STACK_WAIT_MS): Promise<string | null> {
  const collect = contents.mainFrame?.collectJavaScriptCallStack;
  if (!collect) {
    return null;
  }
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<string>((resolve) => {
    timer = setTimeout(() => resolve(""), waitMs);
  });
  try {
    const stack = await Promise.race([collect.call(contents.mainFrame).then((s) => (s ? s : null)), timeout]);
    return stack;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

function windowState(win: WatchedWindow): string {
  const parts = [win.isVisible() ? "shown" : "hidden"];
  if (win.isMinimized()) {
    parts.push("minimized");
  }
  parts.push(win.isFocused() ? "focused" : "not focused");
  return parts.join(", ");
}

/** Logs the window's page freezing (with its stack), answering again, and its process ending. */
export function watchWindow(win: WatchedWindow, log: Log, now: () => number = Date.now, waitMs = STACK_WAIT_MS) {
  let since: number | null = null;
  win.webContents.on("unresponsive", () => {
    if (since !== null) {
      return;
    }
    const at = now();
    since = at;
    log(`The launcher's page stopped responding (window ${windowState(win)})`);
    void pageStack(win.webContents, waitMs).then((stack) => {
      if (stack === null) {
        log("The launcher's page: its JavaScript stack could not be read");
      } else if (stack === "") {
        log(`The launcher's page: no JavaScript ran in ${Math.round(waitMs / 1000)} s (stuck outside scripts)`);
      } else {
        const text = stack.trim().replace(/\s*\n\s*/g, " | ");
        log(`The launcher's page is stuck in: ${text.slice(0, STACK_MAX_CHARS)}`);
      }
    });
  });
  win.webContents.on("responsive", () => {
    if (since === null) {
      return;
    }
    log(`The launcher's page responds again after ${((now() - since) / 1000).toFixed(1)} s`);
    since = null;
  });
  win.webContents.on("render-process-gone", (_event: unknown, details: GoneDetails) => {
    since = null;
    log(`The launcher's page process ended: ${details.reason}, exit code ${details.exitCode}`);
  });
}

/** Logs the launcher's other processes (GPU, network, utility) ending, but not as they close normally. */
export function watchChildProcesses(app: { on(event: "child-process-gone", listener: Listener): unknown }, log: Log) {
  app.on("child-process-gone", (_event: unknown, details: GoneDetails) => {
    if (details.reason === "clean-exit") {
      return;
    }
    const what = details.name ? `${details.type} (${details.name})` : details.type;
    log(`The launcher's ${what} process ended: ${details.reason}, exit code ${details.exitCode}`);
  });
}

/**
 * Logs the main process not running its timers for `logOverMs` or more (blocked by its own work; the computer sleeping
 * looks the same). Every IPC answer and window event waits for it, so the window freezes meanwhile.
 */
export function watchMainLoop(
  log: Log,
  {
    everyMs = 1000,
    logOverMs = 3000,
    now = Date.now,
  }: { everyMs?: number; logOverMs?: number; now?: () => number } = {},
): () => void {
  let last = now();
  const timer = setInterval(() => {
    const at = now();
    const late = at - last - everyMs;
    last = at;
    if (late >= logOverMs) {
      log(`The launcher's main process ran nothing for ${(late / 1000).toFixed(1)} s (busy, or the computer slept)`);
    }
  }, everyMs);
  timer.unref?.();
  return () => clearInterval(timer);
}
