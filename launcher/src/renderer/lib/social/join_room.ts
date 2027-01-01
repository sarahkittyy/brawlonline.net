import type { PublicRoom } from "@accounts/types";
import { PPLUS_ONLINE_GAME } from "@common/online_games";

/**
 * Joining a room by its code from anywhere a name is (a friend's JOIN, "Join their room" in a
 * player's menu; docs/design/friends.md), without each of those importing the game hand-off
 * (use_hand_off.ts loads the play button's stores). SocialRoot, which holds the hand-off, registers
 * it here while the chat is there.
 */
type Joiner = (code: string, game?: string, replaceGame?: boolean) => Promise<boolean>;

let joiner: Joiner | undefined;

export function setRoomJoiner(fn: Joiner | undefined) {
  joiner = fn;
}

/**
 * Hands the code to the game (or starts it with it); false when nothing could take it. With `game` (mm's id), the
 * client is switched to that game first, as a click on a room in Home's list does: the hand-off goes to the game the
 * client plays. `replaceGame`: another main game that is open and idle closes for it (a tournament's set).
 */
export function joinRoomByCode(code: string, game?: string, replaceGame?: boolean): Promise<boolean> {
  return joiner ? joiner(code, game, replaceGame) : Promise.resolve(false);
}

/** A public room of the list, in its own game (Project+'s rooms have none). */
export function joinPublicRoom(room: Pick<PublicRoom, "code" | "game">): Promise<boolean> {
  return joinRoomByCode(room.code, room.game || PPLUS_ONLINE_GAME);
}

/**
 * The joiner SocialRoot registers: a room of another game switches the client to it (Settings `onlineGame`) before the
 * hand-off. Without the switch "Join their room" for a friend in a Cobalt room, with the client on Project+, started
 * (or handed the code to) Project+.
 */
export function roomJoiner(deps: {
  handOff: (code: string, replaceGame?: boolean) => Promise<boolean>;
  currentGame: () => string;
  setGame: (id: string) => Promise<void>;
}): Joiner {
  return async (code, game, replaceGame) => {
    if (game !== undefined && game !== deps.currentGame()) {
      await deps.setGame(game);
    }
    return replaceGame ? deps.handOff(code, true) : deps.handOff(code);
  };
}
