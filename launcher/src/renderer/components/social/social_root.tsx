import { QUEUE_RANKED_PAIRED, QUEUE_UNRANKED_PAIRED } from "@dolphin/hand_off_target";
import type { SearchFound } from "@social/types";
import log from "electron-log";
import React, { useCallback, useEffect, useRef, useState } from "react";

import { LinkRequestDialog } from "@/components/connections/link_requests";
import { useAccount } from "@/lib/hooks/use_account";
import { useOnlineGame, useOnlineGameStore } from "@/lib/hooks/use_online_game";
import { useToasts } from "@/lib/hooks/use_toasts";
import {
  LAUNCHER_SEARCH_CHECK_MS,
  LAUNCHER_SEARCH_GIVE_UP_MS,
  takeSearchFound,
  useLauncherSearch,
} from "@/lib/queue/use_launcher_search";
import { useSocialFeeds } from "@/lib/social/feeds";
import { roomJoiner, setRoomJoiner } from "@/lib/social/join_room";
import { useHandOff } from "@/lib/social/use_hand_off";
import { arrivedRoom, PENDING_ROOM_MS, useSocial } from "@/lib/social/use_social";
import { useSocialActions } from "@/lib/social/use_social_actions";
import { useServices } from "@/services";

import { ChatDock } from "./chat_dock";
import { InviteNotifications } from "./invite_notifications";
import { PlayerMenuHost } from "./player_menu";
import { SocialMessages as Messages } from "./social.messages";

/** How often a running game is asked whether a search's match is in a game it could not switch to. */
const SWITCH_POLL_MS = 1000;
/**
 * How long it is still asked after the search ends: the match ends the search before the game names the other game,
 * and EmissaryRecomp first waits up to 50 s for a snapshot made for it (docs/design/game-switch.md §4.7).
 */
const SWITCH_WATCH_AFTER_MS = 2 * 60_000;

/**
 * The launcher's chat around the pages: the tab bar at the bottom (it takes its height from the
 * page), the invite pop-ups and the player menu of the names around the pages (PlayerMenuHost). Answers to the player's own invites come here: an accepted Direct
 * invite sends this player's game to Direct 1v1 with the other player's code.
 */
export const SocialRoot = React.memo(function SocialRoot() {
  useSocialFeeds();
  const loggedIn = useAccount((s) => s.user != null && s.userData?.playKey != null);
  const { showInfo, showSuccess, showWarning } = useToasts();
  const handOff = useHandOff();
  const { invite } = useSocialActions();
  const pendingRoom = useSocial((s) => s.pendingRoom);
  const newRoom = useSocial((s) => arrivedRoom(s.pendingRoom, s.state.room));
  const { setGame } = useOnlineGame();
  const { backendService, dolphinService } = useServices();
  const launcherSearch = useLauncherSearch((s) => s.search != null);
  const launcherSearchSince = useLauncherSearch((s) => s.search?.since ?? null);
  const gameQueue = useSocial((s) => s.state.queue != null);
  const gameSearching = useSocial((s) => s.state.queue?.state === "searching");
  const streamOnline = useSocial((s) => s.state.status === "online");
  // The launcher search matches acted on, by pair: the stream and GET /v1/me/search may both tell one.
  const handledPairs = useRef(new Set<number>());

  // A friend's JOIN and the menus' "Join their room" go through the hand-off here, in the room's game.
  useEffect(() => {
    setRoomJoiner(
      roomJoiner({
        handOff: (code, replaceGame) => handOff(code, undefined, undefined, undefined, replaceGame),
        currentGame: () => useOnlineGameStore.getState().id,
        setGame,
      }),
    );
    return () => setRoomJoiner(undefined);
  }, [handOff, setGame]);

  // The room the player asked for is open: the invites that waited for it go out.
  useEffect(() => {
    if (!newRoom) {
      return;
    }
    for (const player of useSocial.getState().endPendingRoom()) {
      void invite(player);
    }
  }, [newRoom, invite]);

  // It never opened: the waiting invites are dropped, and the player is told.
  useEffect(() => {
    if (!pendingRoom) {
      return;
    }
    const left = pendingRoom.since + PENDING_ROOM_MS - Date.now();
    const timer = setTimeout(() => {
      const waiting = useSocial.getState().endPendingRoom();
      if (waiting.length > 0) {
        showWarning(Messages.roomDidNotOpen(waiting.map((p) => p.displayName).join(", ")));
      }
    }, Math.max(0, left));
    return () => clearTimeout(timer);
  }, [pendingRoom, showWarning]);

  // The search of several games found someone: that game, on that mode's character select, where the player picks and
  // searches; mm pairs the two first (docs/design/every-game.md §6). The paired targets keep that search on the
  // character select (no waiting room: the opponent is already there).
  const onSearchFound = useCallback(
    async (event: SearchFound) => {
      await takeSearchFound(event, {
        handled: handledPairs.current,
        game: () => useOnlineGameStore.getState().id,
        setGame,
        handOff: (mode) => handOff(mode === "ranked" ? QUEUE_RANKED_PAIRED : QUEUE_UNRANKED_PAIRED),
        endPair: () =>
          void backendService.cancelSearch().catch((e) => log.warn("Ending the launcher search's pair failed", e)),
      });
    },
    [backendService, handOff, setGame],
  );

  // A search of several games whose match is in a game the running one could not switch to by itself (no snapshot of
  // it yet, docs/design/game-switch.md §4.3): that game starts with the paired Play of the mode, the opponent held.
  // Asked only around a search, the launcher's or the game's own (the social stream tells it), and while the stream
  // is not there to tell it; it was asked every second all the time (board card, 2026-12-15).
  const switchHandled = useRef<string | null>(null);
  const searchNow = loggedIn && (launcherSearch || gameSearching || !streamOnline);
  const [switchWatch, setSwitchWatch] = useState(false);
  useEffect(() => {
    if (searchNow) {
      setSwitchWatch(true);
      return;
    }
    const timer = setTimeout(() => setSwitchWatch(false), SWITCH_WATCH_AFTER_MS);
    return () => clearTimeout(timer);
  }, [searchNow]);
  useEffect(() => {
    if (!loggedIn || !switchWatch) {
      return;
    }
    const timer = setInterval(() => {
      void dolphinService
        .gameSwitchRequest()
        .then(async (request) => {
          if (!request || request.at === switchHandled.current) {
            return;
          }
          switchHandled.current = request.at;
          log.info(`The search's match is in ${request.gameId}: starting it`);
          await dolphinService.closeNetplayForSwitch();
          await setGame(request.gameId);
          await handOff(request.mode === "ranked" ? QUEUE_RANKED_PAIRED : QUEUE_UNRANKED_PAIRED);
        })
        .catch((e) => log.warn("Starting the game of a search's match failed", e));
    }, SWITCH_POLL_MS);
    return () => clearInterval(timer);
  }, [loggedIn, switchWatch, dolphinService, setGame, handOff]);

  // While the launcher searches, it asks the server now and then: a match or an end sent while the social stream was
  // down would be lost. A search the server can't be asked about ends a while after the server's own limit.
  useEffect(() => {
    if (launcherSearchSince == null) {
      return;
    }
    const timer = setInterval(() => {
      const search = useLauncherSearch.getState().search;
      if (search == null) {
        return;
      }
      if (Date.now() - search.since > LAUNCHER_SEARCH_GIVE_UP_MS) {
        useLauncherSearch.getState().set(null);
        void backendService.cancelSearch().catch((e) => log.warn("Ending the launcher search failed", e));
        return;
      }
      backendService
        .searchStatus()
        .then((status) => {
          if (useLauncherSearch.getState().search?.since !== search.since) {
            return;
          }
          if (status.state === "none") {
            log.info("The launcher search ended on the server");
            useLauncherSearch.getState().set(null);
          } else if (status.state === "found") {
            void onSearchFound(status.found);
          }
        })
        .catch((e) => log.warn("Asking for the launcher search failed", e));
    }, LAUNCHER_SEARCH_CHECK_MS);
    return () => clearInterval(timer);
  }, [launcherSearchSince, backendService, onSearchFound]);

  useEffect(() => {
    return window.launcher.social.onEvent((event) => {
      if (event.type === "invite-answer") {
        const name = event.player.displayName;
        if (!event.accept) {
          showInfo(Messages.declined(name));
        } else if (event.kind === "room" || event.kind === "mods") {
          // An Other Games room's: the invitee's launcher joins it; nothing for this game to do.
          showInfo(Messages.acceptedRoom(name));
        } else {
          showInfo(Messages.acceptedDirect(name));
          void handOff(event.player.connectCode);
        }
      } else if (event.type === "search-found") {
        void onSearchFound(event);
      } else if (event.type === "search-ended") {
        useLauncherSearch.getState().set(null);
      } else if (event.type === "friend-accepted") {
        // A toast, so it goes away by itself (the request's own pop-up doesn't).
        showSuccess(Messages.acceptedYourRequest(event.player.displayName));
      } else if (event.type === "replaced") {
        showWarning(Messages.replaced());
      } else if (event.type === "banned") {
        showWarning(event.message ?? Messages.banned());
      }
    });
  }, [handOff, onSearchFound, showInfo, showSuccess, showWarning]);

  // A search the game started (its own UI), or signing out, ends the launcher's: one search at a time.
  useEffect(() => {
    if (launcherSearch && (gameQueue || !loggedIn)) {
      useLauncherSearch.getState().set(null);
      void backendService.cancelSearch().catch((e) => log.warn("Ending the launcher search failed", e));
    }
  }, [launcherSearch, gameQueue, loggedIn, backendService]);

  if (!loggedIn) {
    return null;
  }
  return (
    <>
      <ChatDock />
      <InviteNotifications />
      <LinkRequestDialog />
      <PlayerMenuHost />
    </>
  );
});
