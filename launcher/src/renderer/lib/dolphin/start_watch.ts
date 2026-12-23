import log from "electron-log";

/**
 * How long a start (Play, Create room, a room or invite the game is sent to) may take before main.log says what it
 * waits for. Bug report #807 (launcher 0.2.58, Windows 10): Play Unranked and Create room stayed on their spinner for
 * minutes, and main.log, which bug reports send at warn and up, could not say at which step.
 */
export const START_SLOW_MS = 20_000;

/**
 * How often the app is told that a start still runs, and its step. A page that has stopped can't say so itself: the
 * app does, once it hears nothing for a while (src-tauri/crates/main/src/start_watch.rs; bug report #991).
 */
export const START_BEAT_MS = 5_000;

let step: string | null = null;
let depth = 0;
let running: string | null = null;

/** Tells the app of the start running now, or of its end. (Tests and stories have no app.) */
const tellApp = () =>
  window.launcher?.common?.tellStart?.(running === null ? null : { what: running, step: step ?? "" });

/** The step the start running now waits at (a start inside another one names its steps in the outer one's line). */
export function startStep(name: string): void {
  step = name;
  if (running !== null) {
    tellApp();
  }
}

/**
 * Runs a start and watches it: once it has taken START_SLOW_MS, a line at warn names the step it waits at; when it
 * ends after that, another says how long it took. A start inside another (Play of several games hands off, a hand-off
 * plays) is watched by the outer one only.
 */
export async function watchStart<T>(what: string, run: () => Promise<T>): Promise<T> {
  if (depth > 0) {
    return await run();
  }
  depth++;
  step = null;
  running = what;
  tellApp();
  const beat = setInterval(tellApp, START_BEAT_MS);
  const at = Date.now();
  let slow = false;
  const timer = setTimeout(() => {
    slow = true;
    log.warn(`${what}: still starting after ${START_SLOW_MS / 1000} s${step ? `, waiting for ${step}` : ""}`);
  }, START_SLOW_MS);
  try {
    return await run();
  } finally {
    clearTimeout(timer);
    clearInterval(beat);
    running = null;
    tellApp();
    depth--;
    if (slow) {
      const took = ((Date.now() - at) / 1000).toFixed(1);
      log.warn(`${what}: done after ${took} s${step ? `, the last step ${step}` : ""}`);
    }
    step = null;
  }
}
