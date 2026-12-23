import type { DiscordLink } from "@accounts/types";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { useAccount } from "@/lib/hooks/use_account";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useServices } from "@/services";

/**
 * The logged-in player's Discord connection, made through Discord's own sign-in (docs/design/coins-backend.md), as
 * Twitch's is (lib/twitch/use_twitch.ts): Connect opens the sign-in in the browser, and the connection is read every
 * few seconds until it shows. The profile shows the connected account.
 */

/** While a connect waits for Discord's sign-in in the browser, the connection is read this often. */
const CONNECT_POLL_MS = 3_000;
/** A connect stops waiting after this long (the player closed the browser tab). */
const CONNECT_WAIT_MS = 5 * 60_000;

/** When the player last opened Discord's sign-in (null: not waiting for it). */
const useConnectWait = create(
  combine({ since: null as number | null }, (set) => ({
    start: () => set({ since: Date.now() }),
    stop: () => set({ since: null }),
  })),
);

/** The logged-in player's Discord connection (undefined until read, and while logged out). Once connected, the profile is read again. */
export const useDiscordLink = (): DiscordLink | undefined => {
  const { backendService } = useServices();
  const queryClient = useQueryClient();
  const uid = useAccount((s) => s.user?.uid);
  const since = useConnectWait((s) => s.since);
  const stop = useConnectWait((s) => s.stop);
  const { data } = useQuery({
    queryKey: ["discordLink", uid],
    queryFn: () => backendService.fetchDiscordLink(),
    enabled: uid != null,
    staleTime: 5 * 60_000,
    refetchOnWindowFocus: true,
    refetchInterval: since != null ? CONNECT_POLL_MS : false,
    retry: false,
  });
  const linked = data?.linked?.id ?? null;
  useEffect(() => {
    if (since == null) {
      return;
    }
    if (linked) {
      stop();
      void queryClient.invalidateQueries({ queryKey: ["profile", uid] });
      return;
    }
    const left = since + CONNECT_WAIT_MS - Date.now();
    const timer = setTimeout(stop, Math.max(0, left));
    return () => clearTimeout(timer);
  }, [since, linked, stop, queryClient, uid]);
  return data;
};

/** Connect (opens Discord's sign-in in the browser) and Disconnect, and whether a connect is waiting. */
export const useDiscordLinkActions = () => {
  const { backendService } = useServices();
  const queryClient = useQueryClient();
  const { showError } = useToasts();
  const uid = useAccount((s) => s.user?.uid);
  const waiting = useConnectWait((s) => s.since != null);
  const start = useConnectWait((s) => s.start);
  return {
    waiting,
    connect: async () => {
      try {
        const url = await backendService.discordConnectUrl();
        start();
        await window.launcher.shell.openExternal(url);
      } catch (err) {
        showError(err);
      }
    },
    disconnect: async () => {
      try {
        await backendService.disconnectDiscord();
      } catch (err) {
        showError(err);
      } finally {
        await queryClient.invalidateQueries({ queryKey: ["discordLink", uid] });
        await queryClient.invalidateQueries({ queryKey: ["profile", uid] });
      }
    },
  };
};
