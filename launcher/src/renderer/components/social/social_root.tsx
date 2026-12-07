import { QUEUE_RANKED, QUEUE_UNRANKED } from "@dolphin/hand_off_target";
import log from "electron-log";
import React, { useEffect } from "react";

import { useAccount } from "@/lib/hooks/use_account";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useLauncherSearch } from "@/lib/queue/use_launcher_search";
import { setRoomJoiner } from "@/lib/social/join_room";
import { useHandOff } from "@/lib/social/use_hand_off";
import { arrivedRoom, PENDING_ROOM_MS, useSocial } from "@/lib/social/use_social";
import { useSocialActions } from "@/lib/social/use_social_actions";
import { useServices } from "@/services";

import { ChatDock } from "./chat_dock";
import { InviteNotifications } from "./invite_notifications";
import { PlayerMenuHost } from "./player_menu";
import { SocialMessages as Messages } from "./social.messages";

/**
 * The launcher's chat around the pages: the tab bar at the bottom (it takes its height from the
 * page), the invite pop-ups and the player menu of the names around the pages (PlayerMenuHost). Answers to the player's own invites come here: an accepted Direct
 * invite sends this player's game to Direct 1v1 with the other player's code.
 */
export const SocialRoot = React.memo(function SocialRoot() {
  const loggedIn = useAccount((s) => s.user != null && s.userData?.playKey != null);
  const { showInfo, showSuccess, showWarning } = useToasts();
  const handOff = useHandOff();
  const { invite } = useSocialActions();
  const pendingRoom = useSocial((s) => s.pendingRoom);
  const newRoom = useSocial((s) => arrivedRoom(s.pendingRoom, s.state.room));
  const { setGame } = useOnlineGame();
  const { backendService } = useServices();
  const launcherSearch = useLauncherSearch((s) => s.search != null);
  const gameQueue = useSocial((s) => s.state.queue != null);

  // A friend's JOIN and the menus' "Join their room" go through the hand-off here.
  useEffect(() => {
    setRoomJoiner(handOff);
    return () => setRoomJoiner(undefined);
  }, [handOff]);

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

  useEffect(() => {
    return window.electron.social.onEvent((event) => {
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
        // The search of several games found someone: that game, on that mode's character select, where the player
        // picks and searches; mm pairs the two first (docs/design/every-game.md §6).
        useLauncherSearch.getState().set(null);
        void (async () => {
          try {
            await setGame(event.game);
          } catch (e) {
            log.warn(`Switching to ${event.game} for a launcher search failed`, e);
          }
          await handOff(event.mode === "ranked" ? QUEUE_RANKED : QUEUE_UNRANKED);
        })();
      } else if (event.type === "search-ended") {
        useLauncherSearch.getState().set(null);
      } else if (event.type === "friend-accepted") {
        // A toast, so it goes away by itself (the request's own pop-up doesn't).
        showSuccess(Messages.acceptedYourRequest(event.player.displayName));
      } else if (event.type === "replaced") {
        showWarning(Messages.replaced());
      } else if (event.type === "banned") {
        showWarning(Messages.banned());
      }
    });
  }, [handOff, setGame, showInfo, showSuccess, showWarning]);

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
      <PlayerMenuHost />
    </>
  );
});
