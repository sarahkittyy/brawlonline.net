import { describe, expect, it } from "vitest";

import { mergeSuggestions } from "./player_filter";

describe("mergeSuggestions", () => {
  const server = [{ uid: "u1", displayName: "bob", connectCode: "BOB#1" }];
  const local = (connectCode: string, displayName: string) => ({
    connectCode,
    displayName,
    characterId: 3,
    costume: 1,
  });

  it("puts the server's opponents first, then the replays' players the server did not name", () => {
    const merged = mergeSuggestions(server, [local("bob#1", "bob"), local("CY#2", "cy")]);
    expect(merged.map((p) => [p.uid, p.connectCode])).toEqual([
      ["u1", "BOB#1"],
      [null, "CY#2"],
    ]);
    expect(merged[1]).toMatchObject({ displayName: "cy", characterId: 3, costume: 1 });
  });

  it("suggests the replays' players alone when the server knows none (staging, production's replays)", () => {
    expect(mergeSuggestions([], [local("CY#2", "cy"), local("", "no code")]).map((p) => p.connectCode)).toEqual([
      "CY#2",
    ]);
  });
});
