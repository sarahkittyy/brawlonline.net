import type { BracketSet, TournamentEvent } from "@accounts/tournament_types";
import type { LiveGameEntry } from "@spectate/types";
import { useEffect } from "react";
import { create } from "zustand";

import { joinRoomByCode } from "@/lib/social/join_room";
import { useSocial } from "@/lib/social/use_social";
import { useLiveGames } from "@/lib/spectate/use_spectate";
import { TournamentsMessages as Messages } from "@/pages/tournaments/tournaments.messages";

import { tournamentApi } from "./api";
import { mainGameOf } from "./event_games";
import { openSetRoom } from "./other_games";
import { act, useTournaments } from "./use_tournaments";

/** How long Play waits for mm to have made the set's room (accounts asks for it within a second of the call). */
const ROOM_WAIT_MS = 8000;

/**
 * A player's Play on their called set (tournaments.md decision 55): hands the set's room to the game as a click on
 * any room does: the event's game, which the client is switched to and which takes the place of another main game that
 * is open and idle. Then says they are here (`answer`): only once the game took it, so a player whose game does not
 * open still owes coming. Resolves to false when the game did not take it (the hand-off shows its own toasts); throws
 * when the set has no room to go to.
 */
export async function playSet(code: string, event: number, set: number): Promise<boolean> {
  // An Other Games event's set is played in a room its players open themselves (other_games.ts): being in it
  // is the answer.
  const settings = useTournaments.getState().reads[code]?.view?.events.find((e) => e.event === event)?.settings;
  if (settings?.game) {
    return openSetRoom(code, event, set);
  }
  const deadline = Date.now() + ROOM_WAIT_MS;
  for (;;) {
    const read = useTournaments.getState().reads[code];
    const mine = read?.view?.events.find((e) => e.event === event)?.you?.set;
    if (mine?.id === set && mine.room) {
      const taken = await joinRoomByCode(mine.room, mainGameOf(settings?.pluginGame).id, true);
      if (taken) {
        // (Already answered, or the set moved on: the room says the rest.)
        await act(tournamentApi.set(code, event, set, { do: "answer" })).catch(() => undefined);
      }
      return taken;
    }
    if (Date.now() > deadline) {
      throw new Error(read?.error ?? Messages.unreachable());
    }
    await new Promise((resolve) => setTimeout(resolve, 700));
    await useTournaments.getState().refresh(code);
  }
}

/**
 * Whether the player is in the room of the set they are called to: there is nothing to press Play for. (An Other Games
 * set's room is the page's own, and its players may leave it and come back.)
 */
export function useInSetRoom(event: TournamentEvent): boolean {
  const room = event.you?.set?.room;
  const mine = useRoomCode();
  return room != null && mine === room;
}

/** The room the player's game is in. */
export const useRoomCode = (): string | undefined => useSocial((s) => s.state.room?.code);

/** The uids of a set's players, once both sides are known. */
export function setPlayers(event: TournamentEvent, set: BracketSet): string[] | null {
  const uids: string[] = [];
  for (const id of set.entries) {
    const entry = id != null ? event.entries.find((e) => e.id === id) : undefined;
    if (!entry) {
      return null;
    }
    uids.push(...entry.members.map((m) => m.uid));
  }
  return uids;
}

/**
 * The Spectate list's game of a set: the one listed as that set's, or, from a server that does not say whose a game is,
 * the one its players (`uids`) are in together. The same two can meet in two events at once.
 */
export function liveGameOf(
  games: LiveGameEntry[] | undefined,
  uids: string[] | null,
  of: { code: string; event: number; set: number },
): LiveGameEntry | undefined {
  if (!games || !uids || uids.length === 0) {
    return undefined;
  }
  return games.find(({ game, players, tournament }) => {
    if (tournament && (tournament.code !== of.code || tournament.event !== of.event || tournament.set !== of.set)) {
      return false;
    }
    return game.state !== "over" && uids.every((uid) => players.some((p) => p.uid === uid));
  });
}

/**
 * A TO's queue to watch a set (decision 56): they are in it as soon as the game has a stream. One set
 * at a time; the launcher looks at the Spectate list until the set's game is on it.
 */
export const useWatchQueue = create<{
  waiting: { code: string; event: number; set: number; uids: string[] } | null;
  queue: (waiting: { code: string; event: number; set: number; uids: string[] }) => void;
  clear: () => void;
}>((set) => ({
  waiting: null,
  queue: (waiting) => set({ waiting }),
  clear: () => set({ waiting: null }),
}));

/** Opens the queued set's game the moment the Spectate list has it (mounted once, while something is queued). */
export function useWatchQueueRunner(onError: (message: string) => void) {
  const waiting = useWatchQueue((s) => s.waiting);
  const { uid, query } = useLiveGames();
  const games = query.data?.games;
  useEffect(() => {
    if (!waiting || !uid) {
      return;
    }
    const game = liveGameOf(games, waiting.uids, waiting);
    if (!game) {
      return;
    }
    useWatchQueue.getState().clear();
    void window.launcher.spectate.watch(uid, game.id).then((result) => {
      if (!result.ok) {
        onError(result.message);
      }
    });
  }, [waiting, uid, games, onError]);
}
