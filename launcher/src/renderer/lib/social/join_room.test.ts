import { afterEach, describe, expect, it, vi } from "vitest";

import { joinPublicRoom, joinRoomByCode, roomJoiner, setRoomJoiner } from "./join_room";

describe("join_room", () => {
  afterEach(() => setRoomJoiner(undefined));

  const setUp = (current: string) => {
    const calls: string[] = [];
    let game = current;
    const deps = {
      handOff: vi.fn(async (code: string) => {
        calls.push(`handOff ${code} in ${game}`);
        return true;
      }),
      currentGame: () => game,
      setGame: vi.fn(async (id: string) => {
        calls.push(`setGame ${id}`);
        game = id;
      }),
    };
    setRoomJoiner(roomJoiner(deps));
    return { calls, deps };
  };

  it("switches to the room's game before handing the code off", async () => {
    const { calls } = setUp("pplus");
    expect(await joinPublicRoom({ code: "KFQB", game: "cobalt-1.34" })).toBe(true);
    expect(calls).toEqual(["setGame cobalt-1.34", "handOff KFQB in cobalt-1.34"]);
  });

  it("a Project+ room (no game) switches a client on a mod back to Project+", async () => {
    const { calls } = setUp("cobalt-1.34");
    await joinPublicRoom({ code: "KFQB", game: null });
    expect(calls).toEqual(["setGame pplus", "handOff KFQB in pplus"]);
  });

  it("does not switch when the client already plays the room's game", async () => {
    const { calls, deps } = setUp("cobalt-1.34");
    await joinPublicRoom({ code: "KFQB", game: "cobalt-1.34" });
    expect(deps.setGame).not.toHaveBeenCalled();
    expect(calls).toEqual(["handOff KFQB in cobalt-1.34"]);
  });

  // A tournament's set: its game takes the place of another main game that is open and idle.
  it("asks for the open game's place only when told to", async () => {
    const { deps } = setUp("cobalt-1.34");
    await joinRoomByCode("KFQB", "pplus", true);
    expect(deps.setGame).toHaveBeenCalledWith("pplus");
    expect(deps.handOff).toHaveBeenLastCalledWith("KFQB", true);
    await joinPublicRoom({ code: "KFQB", game: null });
    expect(deps.handOff).toHaveBeenLastCalledWith("KFQB");
  });
});
