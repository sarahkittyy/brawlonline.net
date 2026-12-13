import { describe, expect, it } from "vitest";

import { correctRoomCode } from "./hand_off_target";

describe("correctRoomCode", () => {
  it("reads an O or a 0 as the Q a room code has (bug report #643)", () => {
    expect(correctRoomCode("SKON")).toBe("SKQN");
    expect(correctRoomCode("SK0N")).toBe("SKQN");
  });

  it("leaves what does not become a room code as it was", () => {
    expect(correctRoomCode("SKQN")).toBe("SKQN");
    expect(correctRoomCode("SKO")).toBe("SKO");
    expect(correctRoomCode("SOAN")).toBe("SOAN");
    expect(correctRoomCode("MODROOM1")).toBe("MODROOM1");
  });
});
