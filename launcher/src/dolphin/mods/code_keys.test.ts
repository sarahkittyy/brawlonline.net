import { describe, expect, it } from "vitest";

import { codeKey, roomCodesFromLists } from "./code_keys";
import type { ModCode } from "./types";

const unlock: ModCode = { name: "Unlock All", kind: "gecko", lines: ["04001234 00000001", "04001238 00000002"] };
const ar: ModCode = { name: "Moon Jump", kind: "ar", lines: ["ABCD-EFGH-IJKLM"] };

describe("code keys", () => {
  it("are the kind and lines, not the name", () => {
    expect(codeKey(unlock)).toMatch(/^[0-9a-f]{64}$/);
    expect(codeKey({ ...unlock, name: "Something else" } as ModCode)).toBe(codeKey(unlock));
    expect(codeKey({ ...unlock, kind: "ar" })).not.toBe(codeKey(unlock));
    expect(codeKey({ ...unlock, lines: [...unlock.lines].reverse() })).not.toBe(codeKey(unlock));
    expect(codeKey({ kind: "gecko", lines: ["04001234 00000001 04001238 00000002"] })).not.toBe(codeKey(unlock));
  });

  it("find the room's codes in the player's own lists, in the room's order and under its names", () => {
    const codes = roomCodesFromLists(["Host's AR", "Host's unlock"], [codeKey(ar), codeKey(unlock)], [unlock, ar]);
    expect(codes).toEqual([
      { name: "Host's AR", kind: "ar", lines: ar.lines },
      { name: "Host's unlock", kind: "gecko", lines: unlock.lines },
    ]);
    expect(roomCodesFromLists(undefined, undefined, [])).toEqual([]);
  });

  it("are not found when one is missing, or the room sent no key for a name", () => {
    expect(roomCodesFromLists(["A", "B"], [codeKey(unlock), codeKey(ar)], [unlock])).toBeNull();
    expect(roomCodesFromLists(["A"], [], [unlock])).toBeNull();
    // A code changed in the player's list (another line) is another code.
    const changed = { ...unlock, lines: ["04001234 00000009"] };
    expect(roomCodesFromLists(["A"], [codeKey(unlock)], [changed])).toBeNull();
  });
});
