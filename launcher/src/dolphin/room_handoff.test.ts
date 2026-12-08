import { mkdtemp, readFile, rm, writeFile } from "fs/promises";
import os from "os";
import path from "path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { QUEUE_RANKED_PAIRED, QUEUE_UNRANKED_PAIRED } from "./hand_off_target";
import type { GameStatus, RoomRequest } from "./room_handoff";
import {
  clearRoomRequest,
  CREATE_ROOM,
  handOffRoom,
  isConnectCode,
  isRoomCode,
  isRulesetCode,
  QUEUE_RANKED,
  QUEUE_UNRANKED,
  readGameStatus,
  requestPath,
  STATUS_FRESH_MS,
  statusPath,
  writeRoomRequest,
} from "./room_handoff";

describe("room hand-off", () => {
  let dir: string;
  beforeEach(async () => {
    dir = await mkdtemp(path.join(os.tmpdir(), "room-handoff-"));
  });
  afterEach(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  const writeStatus = (s: Partial<GameStatus>) =>
    writeFile(
      statusPath(dir),
      JSON.stringify({ version: 1, state: "idle", updatedAt: new Date().toISOString(), ...s }),
    );
  const readRequest = async (): Promise<RoomRequest | null> => {
    try {
      return JSON.parse(await readFile(requestPath(dir), "utf8"));
    } catch {
      return null;
    }
  };
  const fast = { ackTimeoutMs: 300, pollMs: 20 };

  it("knows room codes", () => {
    expect(isRoomCode("KFQB")).toBe(true);
    for (const bad of ["kfqb", "KFQ", "KAQB", "KYQB", "KFQBB", ""]) {
      expect(isRoomCode(bad)).toBe(false);
    }
  });

  it("knows connect codes", () => {
    for (const ok of ["SARA#1", "AB#9999", "ABCD#123"]) {
      expect(isConnectCode(ok)).toBe(true);
    }
    for (const bad of ["sara#1", "A#1", "ABCDE#1", "ABCD#1234", "AB#0", "AB#", "AB1", "AB#12a", "KFQB"]) {
      expect(isConnectCode(bad)).toBe(false);
    }
  });

  it("writes a Direct request for a connect code", async () => {
    const req = await writeRoomRequest(dir, "SARA#12", new Date("2026-10-10T12:00:00Z"));
    expect(await readRequest()).toEqual({
      version: 1,
      id: req.id,
      kind: "direct",
      connectCode: "SARA#12",
      createdAt: "2026-10-10T12:00:00.000Z",
    });
  });

  it("writes a create request", async () => {
    const req = await writeRoomRequest(dir, CREATE_ROOM, new Date("2026-10-10T12:00:00Z"));
    expect(await readRequest()).toEqual({
      version: 1,
      id: req.id,
      kind: "create",
      createdAt: "2026-10-10T12:00:00.000Z",
    });
  });

  it("writes a create request with a ruleset", async () => {
    const req = await writeRoomRequest(dir, CREATE_ROOM, new Date("2026-10-10T12:00:00Z"), "KFQBTR");
    expect(await readRequest()).toEqual({
      version: 1,
      id: req.id,
      kind: "create",
      ruleset: "KFQBTR",
      createdAt: "2026-10-10T12:00:00.000Z",
    });
    // Only a create takes one, and only a ruleset code.
    await expect(writeRoomRequest(dir, "KFQB", new Date(), "KFQBTR")).rejects.toThrow();
    await expect(writeRoomRequest(dir, CREATE_ROOM, new Date(), "kfqbtr")).rejects.toThrow();
    await expect(writeRoomRequest(dir, CREATE_ROOM, new Date(), "KFQB")).rejects.toThrow();
    await expect(writeRoomRequest(dir, CREATE_ROOM, new Date(), "AEIOUY")).rejects.toThrow();
    expect(isRulesetCode("BCDFGH")).toBe(true);
    expect(isRulesetCode("BCDFG")).toBe(false);
  });

  it("writes a private create request", async () => {
    const at = new Date("2026-10-24T12:00:00Z");
    let req = await writeRoomRequest(dir, CREATE_ROOM, at, "KFQBTR", true);
    expect(await readRequest()).toEqual({
      version: 1,
      id: req.id,
      kind: "create",
      ruleset: "KFQBTR",
      public: false,
      createdAt: "2026-10-24T12:00:00.000Z",
    });
    req = await writeRoomRequest(dir, CREATE_ROOM, at, undefined, true);
    expect(await readRequest()).toEqual({
      version: 1,
      id: req.id,
      kind: "create",
      public: false,
      createdAt: "2026-10-24T12:00:00.000Z",
    });
    // A public create says nothing (the game's default); only a create can be private.
    await writeRoomRequest(dir, CREATE_ROOM, at, "KFQBTR", false);
    expect(await readRequest()).not.toHaveProperty("public");
    await expect(writeRoomRequest(dir, "KFQB", at, undefined, true)).rejects.toThrow();
  });

  it("writes a queue request for Play unranked and Play ranked", async () => {
    for (const queue of [QUEUE_UNRANKED, QUEUE_RANKED]) {
      const req = await writeRoomRequest(dir, queue, new Date("2026-10-12T12:00:00Z"));
      expect(await readRequest()).toEqual({
        version: 1,
        id: req.id,
        kind: "queue",
        queue,
        createdAt: "2026-10-12T12:00:00.000Z",
      });
    }
    await expect(writeRoomRequest(dir, QUEUE_RANKED, new Date(), "KFQBTR")).rejects.toThrow();
    await expect(writeRoomRequest(dir, "Ranked", new Date())).rejects.toThrow();
  });

  it("marks the queue request of a launcher search that found the opponent as paired", async () => {
    for (const [code, queue] of [
      [QUEUE_UNRANKED_PAIRED, QUEUE_UNRANKED],
      [QUEUE_RANKED_PAIRED, QUEUE_RANKED],
    ] as const) {
      const req = await writeRoomRequest(dir, code, new Date("2026-12-08T12:00:00Z"));
      expect(await readRequest()).toEqual({
        version: 1,
        id: req.id,
        kind: "queue",
        queue,
        paired: true,
        createdAt: "2026-12-08T12:00:00.000Z",
      });
    }
  });

  it("hands a create with its ruleset to a running game", async () => {
    await writeStatus({});
    const pending = handOffRoom(dir, CREATE_ROOM, { ...fast, watchAfterAcceptMs: 50, ruleset: "MNPQRS" });
    let req: RoomRequest | null = null;
    while (!(req = await readRequest())) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    expect(req).toMatchObject({ kind: "create", ruleset: "MNPQRS" });
    await writeStatus({ lastRequest: { id: req.id, result: "accepted" } });
    expect(await pending).toEqual({ outcome: "accepted" });
  });

  it("hands a private create to a running game", async () => {
    await writeStatus({});
    const pending = handOffRoom(dir, CREATE_ROOM, { ...fast, watchAfterAcceptMs: 50, isPrivate: true });
    let req: RoomRequest | null = null;
    while (!(req = await readRequest())) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    expect(req).toMatchObject({ kind: "create", public: false });
    await writeStatus({ lastRequest: { id: req.id, result: "accepted" } });
    expect(await pending).toEqual({ outcome: "accepted" });
  });

  it("a create answered accepted and then failed reports the failure", async () => {
    await writeStatus({});
    const pending = handOffRoom(dir, CREATE_ROOM, { ...fast, watchAfterAcceptMs: 400 });
    let req: RoomRequest | null = null;
    while (!(req = await readRequest())) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    await writeStatus({ lastRequest: { id: req.id, result: "accepted" } });
    await new Promise((resolve) => setTimeout(resolve, 100));
    await writeStatus({ lastRequest: { id: req.id, result: "failed", message: "Too many rooms. Wait a moment." } });
    expect(await pending).toEqual({ outcome: "refused", message: "Too many rooms. Wait a moment." });
  });

  it("writes and clears the request", async () => {
    const req = await writeRoomRequest(dir, "KFQB", new Date("2026-10-09T12:00:00Z"));
    expect(await readRequest()).toEqual({
      version: 1,
      id: req.id,
      code: "KFQB",
      createdAt: "2026-10-09T12:00:00.000Z",
    });
    expect(await clearRoomRequest(dir, "someone-else")).toBe(false);
    expect(await readRequest()).not.toBeNull();
    expect(await clearRoomRequest(dir, req.id)).toBe(true);
    expect(await readRequest()).toBeNull();
    await expect(writeRoomRequest(dir, "nope")).rejects.toThrow();
  });

  it("reads the status: missing, stale or fresh", async () => {
    expect(await readGameStatus(dir)).toEqual({ kind: "missing" });
    await writeFile(statusPath(dir), "{not json");
    expect(await readGameStatus(dir)).toEqual({ kind: "missing" });
    await writeStatus({ state: "busy" });
    expect((await readGameStatus(dir)).kind).toBe("fresh");
    expect((await readGameStatus(dir, Date.now() + STATUS_FRESH_MS + 1000)).kind).toBe("stale");
  });

  it("refuses at once when the game is busy, without writing anything", async () => {
    await writeStatus({ state: "busy", screen: "match" });
    expect(await handOffRoom(dir, "KFQB", fast)).toEqual({ outcome: "busy" });
    expect(await readRequest()).toBeNull();
  });

  it("asks a busy game on another screen, which says what to do (bug report #224)", async () => {
    await writeStatus({ state: "busy", screen: "other" });
    const pending = handOffRoom(dir, "KFQB", fast);
    let req: RoomRequest | null = null;
    while (!(req = await readRequest())) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    await writeStatus({
      state: "busy",
      screen: "other",
      lastRequest: { id: req.id, result: "refused", message: "Go back to the menus first." },
    });
    expect(await pending).toEqual({ outcome: "refused", message: "Go back to the menus first." });
  });

  it("returns the game's answer to the request", async () => {
    await writeStatus({ state: "idle", screen: "menus" });
    // A stand-in game: answers the request the moment it appears.
    const game = (result: "accepted" | "refused", state: "idle" | "busy" = "idle") =>
      (async () => {
        for (let i = 0; i < 50; i++) {
          const req = await readRequest();
          if (req) {
            await clearRoomRequest(dir);
            await writeStatus({ state, lastRequest: { id: req.id, result, message: "Can't go there now." } });
            return;
          }
          await new Promise((resolve) => setTimeout(resolve, 10));
        }
      })();
    let [res] = await Promise.all([handOffRoom(dir, "KFQB", fast), game("accepted")]);
    expect(res).toEqual({ outcome: "accepted" });
    [res] = await Promise.all([handOffRoom(dir, "KFQB", fast), game("refused", "busy")]);
    expect(res).toEqual({ outcome: "busy" });
    // The game is idle again (its last answer said busy, which alone would refuse at once).
    await writeStatus({ state: "idle" });
    [res] = await Promise.all([handOffRoom(dir, "KFQB", fast), game("refused")]);
    expect(res).toEqual({ outcome: "refused", message: "Can't go there now." });
  });

  it("takes the request back when no game answers (an older Dolphin)", async () => {
    expect(await handOffRoom(dir, "KFQB", fast)).toEqual({ outcome: "no-response" });
    expect(await readRequest()).toBeNull();
    // A stale busy status (a game that crashed) does not block: it is treated as unknown.
    await writeStatus({ state: "busy", updatedAt: new Date(Date.now() - 60_000).toISOString() });
    expect(await handOffRoom(dir, "KFQB", fast)).toEqual({ outcome: "no-response" });
  });
});
