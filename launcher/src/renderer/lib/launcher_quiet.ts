import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { create } from "zustand";

import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useSocial } from "@/lib/social/use_social";

/**
 * The launcher keeps quiet while a game plays and nobody looks at it: with a game, a replay or a spectated game open
 * and the launcher's window not focused (or hidden), its lists stop drawing again. The online list keeps the players
 * it showed (use_social.ts holdOnlineList), the room and live game lists stop polling, their clocks stop; all of it
 * catches up the moment the window is focused again (a click on it focuses it first).
 *
 * Bug report #632 (launcher 0.2.45, an 8 GB M1 Mac, a busy evening): the launcher drew its lists again on every change
 * of hundreds of players online and every room and live game poll, and the game beside it stuttered; closing the
 * Online list and leaving Play and Spectate made it much better.
 */
export const useLauncherQuiet = create(() => ({ quiet: false }));

/** Whether the launcher is quiet now (useLauncherQuiet), for code outside React. */
export const launcherQuiet = (): boolean => useLauncherQuiet.getState().quiet;

/** Quiet when a game or a playback is open and the window is not looked at. */
export function quietNow(game: boolean, focused: boolean, hidden: boolean): boolean {
  return hidden || (game && !focused);
}

/** Follows the window's focus and the open games; `onChange` hears each change (the online list's hold). */
export function installLauncherQuiet(onChange: (quiet: boolean) => void): () => void {
  const update = () => {
    const { netplayOpened, playbackOpened } = useDolphinStore.getState();
    const quiet = quietNow(netplayOpened || playbackOpened, document.hasFocus(), document.hidden);
    if (quiet !== useLauncherQuiet.getState().quiet) {
      useLauncherQuiet.setState({ quiet });
      onChange(quiet);
    }
  };
  window.addEventListener("focus", update);
  window.addEventListener("blur", update);
  document.addEventListener("visibilitychange", update);
  const unsubscribe = useDolphinStore.subscribe(update);
  update();
  return () => {
    window.removeEventListener("focus", update);
    window.removeEventListener("blur", update);
    document.removeEventListener("visibilitychange", update);
    unsubscribe();
  };
}

/** The polled lists quiet stops (use_room_list.ts, use_spectate.ts, friend_activity.ts). */
const QUIET_LISTS = [["publicRooms"], ["liveGames"]];

/**
 * Once the launcher is looked at again, the lists it stopped polling are read at once, not at their next poll; not the
 * room list while the social stream carries it (social/feeds.ts gives it the latest itself).
 */
export function useLauncherQuietWake(): void {
  const queryClient = useQueryClient();
  const quiet = useLauncherQuiet((s) => s.quiet);
  const roomsFeed = useSocial((s) => s.state.feeds?.rooms ?? false);
  const was = useRef(quiet);
  useEffect(() => {
    if (was.current && !quiet) {
      for (const queryKey of QUIET_LISTS) {
        if (roomsFeed && queryKey[0] === "publicRooms") {
          continue;
        }
        void queryClient.refetchQueries({ queryKey, type: "active" });
      }
    }
    was.current = quiet;
  }, [quiet, queryClient, roomsFeed]);
}
