import type { GamesState } from "@dolphin/games/types";
import { describe, expect, it } from "vitest";

import type { HomeGame } from "@/lib/home_games/use_home_games";

import { blockedPlayText } from "./blocked_rows";

const game = (label: string, over: object, caps: object = {}): HomeGame =>
  ({
    label,
    item: { key: label, name: label, pplus: false, ...over },
    caps: {
      online: { id: label },
      unranked: true,
      ranked: true,
      twos: false,
      rooms: "pplus",
      ...caps,
    },
  } as unknown as HomeGame);
const rex = game("REX", {
  entry: { game: { id: "rex" }, status: "notInstalled" },
});
const pplus = game("Project+", { pplus: true });
const state = (over: object) => ({ job: null, queued: [], error: null, ...over } as unknown as GamesState);

describe("blockedPlayText (bug report #991)", () => {
  it("names the ticked game whose files are not here, and the client's game", () => {
    expect(blockedPlayText([rex], state({}), "rex-0.5")).toBe(
      "Play is greyed out: no ticked game can be played yet: REX (not here); the client's game is rex-0.5",
    );
  });

  it("says a download running, waiting or failed", () => {
    const text = (over: object) => blockedPlayText([rex], state(over), "rex-0.5");
    expect(text({ job: { id: "rex", phase: "check", done: 1, total: 8 } })).toContain(
      "REX (downloading, check 1 of 8)",
    );
    expect(text({ queued: ["rex"] })).toContain("REX (waiting for another download)");
    expect(text({ error: { id: "rex", message: "Not enough disk space" } })).toContain(
      "REX (not here; its download failed: Not enough disk space)",
    );
  });

  it("is null while a ticked game can be played, or none has a search", () => {
    expect(blockedPlayText([pplus, rex], state({}), "pplus")).toBeNull();
    expect(blockedPlayText([], state({}), "pplus")).toBeNull();
    expect(
      blockedPlayText([game("GNT4", {}, { online: null, unranked: false, ranked: false })], null, "pplus"),
    ).toBeNull();
  });
});
