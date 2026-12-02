import type { BrawlbackState } from "@dolphin/brawlback/types";
import { describe, expect, it } from "vitest";

import { brawlbackInSetUp, brawlbackJobPercent, brawlbackMatchLook, brawlbackSteps } from "./use_brawlback";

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
  error: null,
  ...over,
});
const installed = { installed: { version: "v1.0.0", bytes: 1 }, latest: null };

describe("brawlbackSteps", () => {
  it("runs the job's step, with the ones before it done", () => {
    expect(brawlbackSteps(state({ job: { kind: "dolphin", phase: "download", current: 1, total: 2 } }))).toEqual({
      dolphin: "running",
      card: "pending",
      disc: "pending",
    });
    expect(
      brawlbackSteps(
        state({
          status: "needsCard",
          dolphin: installed,
          job: { kind: "card", phase: "copy", current: 1, total: 2 },
        }),
      ),
    ).toEqual({ dolphin: "done", card: "running", disc: "pending" });
    expect(
      brawlbackSteps(
        state({
          status: "needsDisc",
          dolphin: installed,
          cardReady: true,
          disc: { status: "checking", md5: null },
          job: { kind: "disc", phase: "verify", current: 1, total: 2 },
        }),
      ),
    ).toEqual({ dolphin: "done", card: "done", disc: "running" });
  });

  it("marks the step the status waits on as failed when an error stopped it", () => {
    expect(brawlbackSteps(state({ error: "HTTP 503" }))).toEqual({
      dolphin: "failed",
      card: "pending",
      disc: "pending",
    });
    expect(brawlbackSteps(state({ status: "needsCard", dolphin: installed, error: "No space" })).card).toBe("failed");
  });

  it("leaves a cancelled step to run (no error, no job)", () => {
    expect(brawlbackSteps(state()).dolphin).toBe("pending");
  });

  it("keeps a card from before as done while Brawlback's Dolphin downloads again", () => {
    expect(
      brawlbackSteps(state({ cardReady: true, job: { kind: "dolphin", phase: "download", current: 0, total: 0 } })),
    ).toEqual({ dolphin: "running", card: "done", disc: "pending" });
  });

  it("stops at the disc when there is none, or it is not one Brawlback pairs", () => {
    const at = { dolphin: installed, cardReady: true };
    expect(brawlbackSteps(state({ ...at, status: "needsDisc", disc: { status: "none", md5: null } })).disc).toBe(
      "failed",
    );
    expect(brawlbackSteps(state({ ...at, status: "discUnlisted", disc: { status: "unlisted", md5: "ab" } }))).toEqual({
      dolphin: "done",
      card: "done",
      disc: "failed",
    });
    // Not read yet: it has yet to run.
    expect(brawlbackSteps(state({ ...at, status: "needsDisc" })).disc).toBe("pending");
  });

  it("has every step done once crossplay is ready or switched off", () => {
    for (const status of ["ready", "off"] as const) {
      expect(brawlbackSteps(state({ status }))).toEqual({ dolphin: "done", card: "done", disc: "done" });
    }
  });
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
