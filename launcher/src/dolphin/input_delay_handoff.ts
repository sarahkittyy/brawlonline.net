/**
 * The Input Delay setting, changed while the game runs (docs/rooms-protocol.md §5).
 *
 * `input-delay.json`, launcher -> game, in Dolphin's online folder (`<User>/Online/`, next to
 * `join-room.json`): `{version, id, inputDelay, offlineDelay, createdAt}`, `inputDelay` a profile (0
 * Normal, -1 Aggressive, -2 Smooth; common/input_delay.ts), 1-9 frames or -3 for 0 frames;
 * `offlineDelay` the offline input delay's frames (0-9, `offlineDelayFrames`). Either may be left
 * out (a Dolphin from before `offlineDelay` ignores a file without `inputDelay`). The game reads
 * it within half a second, deletes it, keeps the setting (its Dolphin.ini, which the launcher
 * writes too) and plays a running game with it from its next frame: a P+ game
 * or an Other Games room alike. `game-status.json` then says `inputDelay: {setting, current,
 * request}` (`current`: the running game's delay, null without one; `request`: this file's `id`).
 *
 * A Dolphin that has not booted a game yet (Configure) reads it at its first boot, where the
 * setting is already in Dolphin.ini; the launcher removes it before each start.
 */

import { INPUT_DELAY_ZERO_FRAMES } from "@common/input_delay";
import { randomUUID } from "crypto";
import { rename, unlink, writeFile } from "fs/promises";
import path from "path";

export const INPUT_DELAY_REQUEST_FILE = "input-delay.json";

export type InputDelayRequest = {
  version: 1;
  id: string;
  inputDelay?: number;
  offlineDelay?: number;
  createdAt: string;
};

/** What changed: the online setting, the offline delay's frames, or both. */
export type InputDelayChange = { inputDelay?: number; offlineDelay?: number };

export function inputDelayRequestPath(onlineDir: string): string {
  return path.join(onlineDir, INPUT_DELAY_REQUEST_FILE);
}

/** Writes `input-delay.json` atomically (a reader never sees half a file); a newer one replaces it. */
export async function writeInputDelayRequest(
  onlineDir: string,
  change: InputDelayChange,
  now = new Date(),
): Promise<InputDelayRequest> {
  const { inputDelay, offlineDelay } = change;
  if (inputDelay === undefined && offlineDelay === undefined) {
    throw new Error("No input delay to send");
  }
  if (
    inputDelay !== undefined &&
    (!Number.isInteger(inputDelay) || inputDelay < INPUT_DELAY_ZERO_FRAMES || inputDelay > 9)
  ) {
    throw new Error(`Not an input delay: ${inputDelay}`);
  }
  if (offlineDelay !== undefined && (!Number.isInteger(offlineDelay) || offlineDelay < 0 || offlineDelay > 9)) {
    throw new Error(`Not an offline input delay: ${offlineDelay}`);
  }
  const req: InputDelayRequest = {
    version: 1,
    id: randomUUID(),
    ...(inputDelay !== undefined ? { inputDelay } : {}),
    ...(offlineDelay !== undefined ? { offlineDelay } : {}),
    createdAt: now.toISOString(),
  };
  const file = inputDelayRequestPath(onlineDir);
  const tmp = `${file}.${req.id}.tmp`;
  await writeFile(tmp, JSON.stringify(req, null, 2));
  await rename(tmp, file);
  return req;
}

/** Removes `input-delay.json` (one the game never took). */
export async function clearInputDelayRequest(onlineDir: string): Promise<void> {
  await unlink(inputDelayRequestPath(onlineDir)).catch(() => undefined);
}
