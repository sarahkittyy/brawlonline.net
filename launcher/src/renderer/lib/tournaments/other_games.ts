import type { BracketSet, EventGame, EventGameCode, Tournament, TournamentEvent } from "@accounts/tournament_types";
import type { RoomMatch } from "@dolphin/mods/room_match";
import { matchRoom } from "@dolphin/mods/room_match";
import type { ModsState } from "@dolphin/mods/types";
import { useEffect, useState } from "react";
import { create } from "zustand";

import { useServices } from "@/services";

import { useTournaments } from "./use_tournaments";

/**
 * Other Games events (docs/design/tournaments.md §19, §19.5): a set of such an event is played in an Other Games
 * room one of its players opens. mm reserves the room under the set's key; the first of the set's players to
 * press Play hosts it with their own game of the event's disc and the event's codes, the other joins it by its
 * code, and the tournament's staff come in the same way, as a third player.
 */

/** mm's answer to a second host of a set's room: the launcher reads the view again and joins instead. */
export const SET_ROOM_OPEN = "This set's room is open. Join it.";

/** A set's key, as accounts and mm name its room: `<tournament's code>/<event's number>/<set's id>`. */
export function setKey(code: string, event: number, set: number): string {
  return `${code}/${event}/${set}`;
}

export function parseSetKey(key: string): { code: string; event: number; set: number } | null {
  const m = /^([A-Z]{6})\/(\d+)\/(\d+)$/.exec(key);
  return m ? { code: m[1]!, event: Number(m[2]), set: Number(m[3]) } : null;
}

/** What the Other Games page is asked to do for a set (it has the room's own dialogs: the SD card's question, a
 * game that is missing). One at a time; the page takes it once. */
export type SetRoomAsk = { kind: "host"; key: string; game: EventGame } | { kind: "join"; key: string; room: string };

export const useSetRoom = create<{
  ask: SetRoomAsk | null;
  /** The set last asked for: a host told the room is open already joins this set's room instead. */
  last: string | null;
  request: (ask: SetRoomAsk) => void;
  take: () => SetRoomAsk | null;
}>((set, get) => ({
  ask: null,
  last: null,
  request: (ask) => set({ ask, last: ask.key }),
  take: () => {
    const ask = get().ask;
    if (ask) {
      set({ ask: null });
    }
    return ask;
  },
}));

/** The room of a set as this viewer may know it: a player's own (`you.set.room`), or the staff's (`live.room`). */
export function setRoomCode(event: TournamentEvent, set: BracketSet): string | null {
  const mine = event.you?.set;
  return (mine?.id === set.id ? mine.room : null) ?? set.live?.room ?? null;
}

/**
 * Play on an Other Games set, or a TO's way into its room: the Other Games page is opened and asked to host the
 * room (nobody has yet: the player's own game of the event's disc, with the event's codes) or to join it. Both
 * players can press at once: the second host is told the room is open, and joins (the page does, `SET_ROOM_OPEN`).
 */
export async function openSetRoom(code: string, event: number, set: number): Promise<boolean> {
  await useTournaments.getState().refresh(code);
  const view = useTournaments.getState().reads[code]?.view;
  const ev = view?.events.find((e) => e.event === event);
  const found = ev?.bracket?.sets.find((s) => s.id === set);
  const game = ev?.settings.game;
  if (!view || !ev || !found || !game) {
    return false;
  }
  const key = setKey(code, event, set);
  const room = setRoomCode(ev, found);
  if (room) {
    useSetRoom.getState().request({ kind: "join", key, room });
  } else if (ev.you?.set?.id === set) {
    useSetRoom.getState().request({ kind: "host", key, game });
  } else {
    // A TO never opens a set's room: they come into it once one of its players has.
    return false;
  }
  window.location.hash = "#/main/other-games";
  return true;
}

/** The set a room was opened for, while it is still being played: then the room is the set's (no host controls). */
export function roomIsSets(key: string | null | undefined, views: Record<string, { view?: Tournament }>): boolean {
  const parsed = key ? parseSetKey(key) : null;
  if (!parsed) {
    return false;
  }
  const view = views[parsed.code]?.view;
  const set = view?.events.find((e) => e.event === parsed.event)?.bracket?.sets.find((s) => s.id === parsed.set);
  // Not read yet: the room was opened as the set's, and mm refuses the controls anyway.
  return set ? set.status === "ready" : true;
}

/**
 * Where a player stands with an event's game: which of their games plays it, part by part (`matchRoom`, as a
 * room's game is matched: the disc has to be theirs, a card that differs is fine). Null while it is not known:
 * no state yet, or their games of it are still being checked.
 */
export function eventStanding(game: EventGame, mods: ModsState | null, checked = true): RoomMatch | null {
  if (!mods || !checked) {
    return null;
  }
  const discAlone = mods.discAlone ?? {};
  return matchRoom(game.build, mods.builds, (disc) => discAlone[disc]);
}

/**
 * The player's standing with an event's game, kept current while the component shows. The main process checks
 * (hashes) their games that could play it first: one never checked has no parts to compare, and would read as
 * "you do not have it".
 */
export function useEventStanding(game: EventGame | null): { mods: ModsState | null; checked: boolean } {
  const { modsService } = useServices();
  const mods = useModsState(game != null);
  const [checked, setChecked] = useState<string | null>(null);
  const hash = game?.build.hash ?? null;
  useEffect(() => {
    if (!game) {
      return;
    }
    let alive = true;
    void modsService
      .checkGames(game.build)
      .catch(() => undefined)
      .then(() => alive && setChecked(game.build.hash));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modsService, hash]);
  return { mods, checked: hash != null && checked === hash };
}

/** The Other Games state (the player's games, the running room), kept current while the component shows. */
export function useModsState(enabled = true): ModsState | null {
  const { modsService } = useServices();
  const [state, setState] = useState<ModsState | null>(null);
  useEffect(() => {
    if (!enabled) {
      return;
    }
    let alive = true;
    void modsService
      .getState()
      .then((s) => alive && setState(s))
      .catch(() => undefined);
    const stop = modsService.onEvent((event) => {
      if (event.type === "state") {
        setState(event.state);
      }
    });
    return () => {
      alive = false;
      stop();
    };
  }, [modsService, enabled]);
  return enabled ? state : null;
}

export const codeNames = (codes: EventGameCode[]) => codes.map((c) => c.name);
