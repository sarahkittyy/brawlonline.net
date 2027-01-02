import { useQueryClient } from "@tanstack/react-query";
import log from "electron-log";
import { useEffect } from "react";

import { useAccount } from "@/lib/hooks/use_account";
import { useServices } from "@/services";

/**
 * Mounted once (App): a Ranked set that changed the player's rating (the server's `rating` event, sent as the set
 * settles) is read again at once, so Home's rank card, its line and the profile show the new rating without a restart
 * or the card's refresh button (bug report #884). Project+'s rank is the account's (the header and Discord show it
 * too); a mod's and the profile are queries, read again where they are shown and at their next showing. The profile is
 * also read again when the account's links change (its start.gg account shows there).
 */
export const RatingSync = () => {
  const { backendService } = useServices();
  const queryClient = useQueryClient();
  const uid = useAccount((s) => s.user?.uid);

  useEffect(() => {
    if (!uid) {
      return;
    }
    return window.launcher.social.onEvent((event) => {
      if (event.type === "link") {
        void queryClient.invalidateQueries({ queryKey: ["profile", uid], refetchType: "all" });
        return;
      }
      if (event.type !== "rating") {
        return;
      }
      backendService
        .fetchRankedNetplayProfile(uid)
        .then((profile) => {
          if (profile && useAccount.getState().user?.uid === uid) {
            useAccount.getState().updateRanking(profile);
          }
        })
        .catch((err: unknown) => log.warn("Could not read the rating again after a set:", err));
      // `all`: the app never refetches on mount, so a query not shown now is read again now too.
      void queryClient.invalidateQueries({ queryKey: ["rankedProfile", uid], refetchType: "all" });
      void queryClient.invalidateQueries({ queryKey: ["profile", uid], refetchType: "all" });
    });
  }, [uid, backendService, queryClient]);

  return null;
};
