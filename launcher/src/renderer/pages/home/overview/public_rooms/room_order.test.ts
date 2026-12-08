import { describe, expect, it } from "vitest";

import { orderRooms } from "./room_order";

type Room = { code: string; joinable: boolean; status: "waiting" | "in-game"; here: boolean };
const room = (code: string, status: Room["status"], joinable: boolean, here: boolean): Room => ({
  code,
  status,
  joinable,
  here,
});

describe("Home's public rooms", () => {
  it("list open rooms of the player's games, then open rooms of games to download, then full rooms", () => {
    const rooms = [
      room("full-mine", "in-game", false, true),
      room("full-other", "waiting", false, false),
      room("game-other", "in-game", true, false),
      room("wait-other", "waiting", true, false),
      room("game-mine", "in-game", true, true),
      room("wait-mine", "waiting", true, true),
      room("wait-mine-2", "waiting", true, true),
    ];
    expect(orderRooms(rooms, (r) => r.here).map((r) => r.code)).toEqual([
      "wait-mine",
      "wait-mine-2",
      "game-mine",
      "wait-other",
      "game-other",
      "full-mine",
      "full-other",
    ]);
  });

  it("keep the server's order when every game is here", () => {
    const rooms = [room("b", "waiting", true, true), room("a", "waiting", true, true)];
    expect(orderRooms(rooms, () => true).map((r) => r.code)).toEqual(["b", "a"]);
  });
});
