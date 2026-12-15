import type { RoomList } from "@accounts/types";
import { applyPatch, roomListOf } from "@social/feeds";
import type { Feed } from "@social/types";
import type { LiveList } from "@spectate/types";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { create } from "zustand";

import { useAccount } from "@/lib/hooks/use_account";
import { useLauncherQuiet } from "@/lib/launcher_quiet";
import { useSocial } from "@/lib/social/use_social";

/**
 * The social stream's feeds (social/feeds.ts) in the renderer: the room list and the live games put into the queries
 * that used to poll them, which stop polling while their feed comes. The room list feed is on while the stream is;
 * the live games' while something showing them is mounted (Spectate, the Friends tab) and the launcher isn't quiet.
 */

/** Whether the stream carries the room list now (no poll needed). */
export const useRoomsFeed = (): boolean => useSocial((s) => s.state.feeds?.rooms ?? false);

/** Whether the stream carries the live games now. */
export const useLiveFeedOn = (): boolean => useSocial((s) => s.state.feeds?.live ?? false);

/** How many mounted views want the live games. */
const useLiveWanted = create(() => ({ count: 0 }));

/** Asks for the live games feed while `active` (and the component is mounted). */
export const useLiveFeed = (active: boolean) => {
  useEffect(() => {
    if (!active) {
      return;
    }
    useLiveWanted.setState((s) => ({ count: s.count + 1 }));
    return () => useLiveWanted.setState((s) => ({ count: s.count - 1 }));
  }, [active]);
};

/**
 * Keeps the room list and live games queries filled from the feeds (mounted once, in SocialRoot): the main process
 * sends each list whole once, then only its changes, which go over this page's copy. While the launcher is
 * quiet (launcher_quiet.ts) Home's lists keep what they show and get the latest when it wakes; the Discord activity's
 * own room list query follows always (it reads beside a game).
 */
export const useSocialFeeds = () => {
  const queryClient = useQueryClient();
  const uid = useAccount((s) => s.user?.uid);

  // The live games feed: wanted while shown and not quiet.
  useEffect(() => {
    let last: boolean | undefined;
    const sync = () => {
      const want = useLiveWanted.getState().count > 0 && !useLauncherQuiet.getState().quiet;
      if (want !== last) {
        last = want;
        void window.electron.social.setFeeds({ live: want });
      }
    };
    sync();
    const offWanted = useLiveWanted.subscribe(sync);
    const offQuiet = useLauncherQuiet.subscribe(sync);
    return () => {
      offWanted();
      offQuiet();
    };
  }, []);

  useEffect(() => {
    if (!uid) {
      return;
    }
    let heldRooms: RoomList | undefined;
    let heldLive: LiveList | undefined;
    // Each feed's list as the main process sent it: its events after the first are the changes to it.
    const copies: Partial<Record<Feed, Record<string, unknown>>> = {};
    // The feeds whose whole list was asked for again and has not come yet.
    const asked = new Set<Feed>();
    const askWhole = (feed: Feed) => {
      // Asking turns a feed on: the live games only while this page wants them (a change sent before it stopped).
      const want = feed === "rooms" || (useLiveWanted.getState().count > 0 && !useLauncherQuiet.getState().quiet);
      if (want && !asked.has(feed)) {
        asked.add(feed);
        void window.electron.social.setFeeds({ [feed]: true });
      }
    };
    const putRooms = (list: RoomList) => queryClient.setQueryData(["publicRooms", uid], list);
    const putLive = (list: LiveList) => {
      queryClient.setQueryData(["liveGames", uid], list);
      queryClient.setQueryData(["liveGames", uid, "friends"], list);
    };
    const offEvents = window.electron.social.onEvent((event) => {
      if (event.type !== "feed") {
        return;
      }
      let copy: Record<string, unknown>;
      if ("full" in event) {
        copy = event.full;
        asked.delete(event.feed);
      } else {
        const base = copies[event.feed];
        if (!base) {
          // Changes to a list this page never got (it came before the page listened): the whole list again.
          askWhole(event.feed);
          return;
        }
        copy = applyPatch(base, event.patch);
      }
      copies[event.feed] = copy;
      const quiet = useLauncherQuiet.getState().quiet;
      if (event.feed === "rooms") {
        const list = roomListOf(copy) as unknown as RoomList;
        queryClient.setQueryData(["publicRooms", uid, "discord"], list);
        if (quiet) {
          heldRooms = list;
        } else {
          putRooms(list);
        }
      } else {
        const list = copy as unknown as LiveList;
        if (quiet) {
          heldLive = list;
        } else {
          putLive(list);
        }
      }
    });
    const offQuiet = useLauncherQuiet.subscribe(({ quiet }) => {
      if (quiet) {
        return;
      }
      if (heldRooms) {
        putRooms(heldRooms);
        heldRooms = undefined;
      }
      if (heldLive) {
        putLive(heldLive);
        heldLive = undefined;
      }
    });
    // The room list the main process has already (a page loaded again, another account): it sends it whole again.
    askWhole("rooms");
    return () => {
      offEvents();
      offQuiet();
    };
  }, [queryClient, uid]);
};
