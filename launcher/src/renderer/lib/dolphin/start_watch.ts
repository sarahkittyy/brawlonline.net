import log from "electron-log";

/**
 * How long a start (Play, Create room, a room or invite the game is sent to) may take before main.log says what it
 * waits for. Bug report #807 (launcher 0.2.58, Windows 10): Play Unranked and Create room stayed on their spinner for
 * minutes, and main.log, which bug reports send at warn and up, could not say at which step.
 */
export const START_SLOW_MS = 20_000;

let step: string | null = null;
let depth = 0;

/** The step the start running now waits at (a start inside another one names its steps in the outer one's line). */
export function startStep(name: string): void {
  step = name;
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
    depth--;
    if (slow) {
      const took = ((Date.now() - at) / 1000).toFixed(1);
      log.warn(`${what}: done after ${took} s${step ? `, the last step ${step}` : ""}`);
    }
    step = null;
  }
}
