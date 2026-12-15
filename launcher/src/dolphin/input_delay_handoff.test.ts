import { mkdtemp, readdir, readFile, rm } from "fs/promises";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  clearInputDelayRequest,
  INPUT_DELAY_REQUEST_FILE,
  inputDelayRequestPath,
  writeInputDelayRequest,
} from "./input_delay_handoff";

describe("input delay hand-off", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "input-delay-"));
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  it("writes the request the game reads, and a newer one replaces it", async () => {
    const now = new Date("2026-10-20T12:00:00.000Z");
    const first = await writeInputDelayRequest(dir, { inputDelay: 4 }, now);
    const second = await writeInputDelayRequest(dir, { inputDelay: 0 }, now);
    expect(second.id).not.toBe(first.id);
    const onDisk = JSON.parse(await readFile(inputDelayRequestPath(dir), "utf8"));
    expect(onDisk).toEqual({ version: 1, id: second.id, inputDelay: 0, createdAt: "2026-10-20T12:00:00.000Z" });
    // No temporary file is left behind.
    expect(await readdir(dir)).toEqual([INPUT_DELAY_REQUEST_FILE]);
  });

  it("refuses what the game would ignore", async () => {
    for (const bad of [-4, 10, 2.5, Number.NaN]) {
      await expect(writeInputDelayRequest(dir, { inputDelay: bad })).rejects.toThrow();
      await expect(writeInputDelayRequest(dir, { offlineDelay: bad })).rejects.toThrow();
    }
    for (const bad of [-1, 2.5]) {
      await expect(writeInputDelayRequest(dir, { inputDelay: 2, offlineDelay: bad })).rejects.toThrow();
    }
    await expect(writeInputDelayRequest(dir, {})).rejects.toThrow();
    expect(await readdir(dir)).toEqual([]);
  });

  it("sends the offline delay alone or with the online one", async () => {
    const now = new Date("2026-12-07T12:00:00.000Z");
    const alone = await writeInputDelayRequest(dir, { offlineDelay: 1 }, now);
    expect(JSON.parse(await readFile(inputDelayRequestPath(dir), "utf8"))).toEqual({
      version: 1,
      id: alone.id,
      offlineDelay: 1,
      createdAt: "2026-12-07T12:00:00.000Z",
    });
    const both = await writeInputDelayRequest(dir, { inputDelay: 3, offlineDelay: 2 }, now);
    expect(JSON.parse(await readFile(inputDelayRequestPath(dir), "utf8"))).toEqual({
      version: 1,
      id: both.id,
      inputDelay: 3,
      offlineDelay: 2,
      createdAt: "2026-12-07T12:00:00.000Z",
    });
  });

  it("takes the profiles (-1 Aggressive, 0 Normal, -2 Smooth), 0 frames (-3), and half-frames (11-18)", async () => {
    for (const setting of [-1, 0, -2, -3, 11, 12]) {
      const req = await writeInputDelayRequest(dir, { inputDelay: setting });
      expect(JSON.parse(await readFile(inputDelayRequestPath(dir), "utf8")).inputDelay).toBe(setting);
      expect(req.inputDelay).toBe(setting);
    }
  });

  it("clears a request, and nothing when there is none", async () => {
    await writeInputDelayRequest(dir, { inputDelay: 2 });
    await clearInputDelayRequest(dir);
    await clearInputDelayRequest(dir);
    expect(await readdir(dir)).toEqual([]);
  });
});
