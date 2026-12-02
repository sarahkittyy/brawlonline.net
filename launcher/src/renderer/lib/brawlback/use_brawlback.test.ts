import type { BrawlbackRoom, BrawlbackState } from "@dolphin/brawlback/types";
import { describe, expect, it } from "vitest";

import {
  brawlbackConnected,
  brawlbackInSetUp,
  brawlbackJobPercent,
  brawlbackMatchLook,
  brawlbackOtherRooms,
  brawlbackOutdated,
  brawlbackRoomJoin,
  brawlbackRoomsLook,
  brawlbackSearchesToo,
  brawlbackSetUpDone,
} from "./use_brawlback";

const state = (over: Partial<BrawlbackState> = {}): BrawlbackState => ({
  status: "needsDolphin",
  folder: "",
  account: { id: "1", username: "sarah", displayName: "Sarah", avatarUrl: null },
  dolphin: { installed: null, latest: { version: "v1.0.0", downloadBytes: 100 } },
  cardReady: false,
  cardBytes: 100,
  disc: { status: "unknown", md5: null },
  job: null,
  enabled: true,
  connection: "off",
  online: null,
  queue: "idle",
  match: null,
  rooms: null,
  room: null,
  error: null,
  ...over,
});
describe("brawlbackInSetUp", () => {
  it("is the statuses between the sign-in and ready", () => {
    const inSetUp = (
      [
        "unsupported",
        "signedOut",
        "signingIn",
        "needsDolphin",
        "needsCard",
        "needsDisc",
        "discUnlisted",
        "outdated",
        "off",
        "ready",
      ] as const
    ).filter((status) => brawlbackInSetUp(state({ status })));
    expect(inSetUp).toEqual(["needsDolphin", "needsCard", "needsDisc", "discUnlisted"]);
    expect(brawlbackInSetUp(null)).toBe(false);
  });
});

describe("brawlbackJobPercent / brawlbackMatchLook", () => {
  it("is the job's share, 0 while its size is unknown", () => {
    expect(brawlbackJobPercent({ kind: "card", phase: "copy", current: 25, total: 100 })).toBe(25);
    expect(brawlbackJobPercent({ kind: "dolphin", phase: "unpack", current: 0, total: 0 })).toBe(0);
    expect(brawlbackJobPercent(null)).toBe(0);
  });

  it("looks like starting until the game runs", () => {
    const looks = (["closing", "starting", "connecting", "synchronizing", "playing"] as const).map((phase) =>
      brawlbackMatchLook({ id: "m", opponents: ["Zigs"], phase }),
    );
    expect(looks).toEqual(["starting", "starting", "starting", "starting", "playing"]);
  });
});

const STATUSES = [
  "unsupported",
  "signedOut",
  "signingIn",
  "needsDolphin",
  "needsCard",
  "needsDisc",
  "discUnlisted",
  "outdated",
  "off",
  "ready",
] as const;

const room = (over: Partial<BrawlbackRoom> = {}): BrawlbackRoom => ({
  id: "r1",
  name: "friday friendlies",
  game: "project-plus",
  gameName: "Project+",
  players: 2,
  maxPlayers: 4,
  locked: false,
  playable: "yes",
  ...over,
});

describe("brawlbackConnected / brawlbackSetUpDone", () => {
  it("is connected from the sign-in on, set up or not", () => {
    expect(STATUSES.filter((status) => brawlbackConnected(state({ status })))).toEqual([
      "needsDolphin",
      "needsCard",
      "needsDisc",
      "discUnlisted",
      "outdated",
      "off",
      "ready",
    ]);
    expect(brawlbackConnected(null)).toBe(false);
  });

  it("is outdated in that status only", () => {
    expect(STATUSES.filter((status) => brawlbackOutdated(state({ status })))).toEqual(["outdated"]);
    expect(brawlbackOutdated(null)).toBe(false);
  });

  it("also searches Brawlback while an account is connected, the switch is on and Brawlback has not changed", () => {
    expect(STATUSES.filter((status) => brawlbackSearchesToo(state({ status })))).toEqual([
      "needsDolphin",
      "needsCard",
      "needsDisc",
      "discUnlisted",
      "ready",
    ]);
    // During the set-up the status does not tell: the switch does.
    expect(STATUSES.filter((status) => brawlbackSearchesToo(state({ status, enabled: false })))).toEqual([]);
    expect(brawlbackSearchesToo(null)).toBe(false);
  });

  it("has the queue choice once the set-up is done, whichever way the switch stands", () => {
    expect(STATUSES.filter((status) => brawlbackSetUpDone(state({ status })))).toEqual(["off", "ready"]);
    expect(brawlbackSetUpDone(null)).toBe(false);
  });
});

describe("brawlbackRoomsLook", () => {
  it("has no section without a release for this platform, or before main answered", () => {
    expect(brawlbackRoomsLook(null)).toBe("hidden");
    expect(brawlbackRoomsLook(state({ status: "unsupported" }))).toBe("hidden");
  });

  it("is Connect account until an account is connected", () => {
    expect(brawlbackRoomsLook(state({ status: "signedOut", account: null }))).toBe("signedOut");
    expect(brawlbackRoomsLook(state({ status: "signingIn", account: null }))).toBe("signedOut");
  });

  it("is the set-up while it is not done, or one of its jobs runs", () => {
    for (const status of ["needsDolphin", "needsCard", "needsDisc", "discUnlisted"] as const) {
      expect(brawlbackRoomsLook(state({ status, rooms: [room()] }))).toBe("setUp");
    }
    // Brawlback's Dolphin being updated while everything was ready.
    expect(
      brawlbackRoomsLook(
        state({ status: "ready", rooms: [], job: { kind: "dolphin", phase: "download", current: 1, total: 2 } }),
      ),
    ).toBe("setUp");
  });

  it("is outdated while its Dolphin refuses our tickets, rooms listed or not; Retry's download shows as the set-up", () => {
    expect(brawlbackRoomsLook(state({ status: "outdated", error: "ticket v2" }))).toBe("outdated");
    expect(brawlbackRoomsLook(state({ status: "outdated", rooms: [room({ playable: "setUp" })] }))).toBe("outdated");
    expect(
      brawlbackRoomsLook(
        state({ status: "outdated", job: { kind: "dolphin", phase: "download", current: 1, total: 2 } }),
      ),
    ).toBe("setUp");
  });

  it("is the rooms once set up: loading until listed, empty, or the list", () => {
    for (const status of ["ready", "off"] as const) {
      expect(brawlbackRoomsLook(state({ status }))).toBe("loading");
      expect(brawlbackRoomsLook(state({ status, rooms: [] }))).toBe("empty");
      expect(brawlbackRoomsLook(state({ status, rooms: [room()] }))).toBe("list");
    }
  });

  it("stays the rooms while a room's game downloads (no set-up)", () => {
    expect(
      brawlbackRoomsLook(
        state({ status: "ready", rooms: [room()], job: { kind: "game", phase: "download", current: 1, total: 2 } }),
      ),
    ).toBe("list");
  });
});

describe("brawlbackRoomJoin / brawlbackOtherRooms", () => {
  it("joins a playable room, after its game's download where it needs one", () => {
    expect(brawlbackRoomJoin(room())).toBe("join");
    expect(brawlbackRoomJoin(room({ playable: "download" }))).toBe("download");
  });

  it("is full when every place is taken", () => {
    expect(brawlbackRoomJoin(room({ players: 4 }))).toBe("full");
    expect(brawlbackRoomJoin(room({ players: 2, maxPlayers: 2, playable: "download" }))).toBe("full");
  });

  it("can't join before the set-up is done, or a game this launcher can't start (full or not)", () => {
    expect(brawlbackRoomJoin(room({ playable: "setUp" }))).toBe("setUp");
    expect(brawlbackRoomJoin(room({ playable: "no" }))).toBe("no");
    expect(brawlbackRoomJoin(room({ playable: "no", players: 4 }))).toBe("no");
  });

  it("lists the rooms other than the one the player is in", () => {
    const rooms = [room(), room({ id: "r2" }), room({ id: "r3" })];
    expect(brawlbackOtherRooms(state({ rooms })).map((r) => r.id)).toEqual(["r1", "r2", "r3"]);
    const joined = { ...rooms[1], members: [{ id: "a", name: "Sarah", host: false, me: true }] };
    expect(brawlbackOtherRooms(state({ rooms, room: joined })).map((r) => r.id)).toEqual(["r1", "r3"]);
    expect(brawlbackOtherRooms(state({ rooms: null, room: joined }))).toEqual([]);
  });
});
