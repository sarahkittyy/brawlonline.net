import type { LinkedAccount } from "@accounts/tournament_types";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { useAccount } from "@/lib/hooks/use_account";
import { useToasts } from "@/lib/hooks/use_toasts";

import { useConnections } from "./use_connections";

/**
 * The logged-in player's start.gg account, connected through start.gg's own sign-in (docs/design/tournaments.md §21),
 * in the shape of Discord's (lib/discord/use_discord_link.ts) for the same rows: Connect opens the sign-in in the
 * browser. Nothing is polled: the server says when the link is made (use_connections.ts), and the links are read once
 * more when the player comes back to the launcher.
 */

/** A connect stops waiting after this long (the player closed the browser tab). */
const CONNECT_WAIT_MS = 5 * 60_000;

/** When the player last opened start.gg's sign-in (null: not waiting for it). */
const useConnectWait = create(
  combine({ since: null as number | null }, (set) => ({
    start: () => set({ since: Date.now() }),
    stop: () => set({ since: null }),
  })),
);

export type StartggLink = { available: boolean; linked: LinkedAccount | null };

/** The player's start.gg link (undefined until read, and while logged out). */
export const useStartggLink = (): StartggLink | undefined => {
  const links = useConnections((s) => s.links);
  const load = useConnections((s) => s.load);
  const since = useConnectWait((s) => s.since);
  const stop = useConnectWait((s) => s.stop);
  const linked = links?.links.find((l) => l.platform === "startgg") ?? null;
  const done = linked != null;
  useEffect(() => {
    if (since == null) {
      return;
    }
    if (done) {
      stop();
      return;
    }
    const back = () => void load();
    window.addEventListener("focus", back);
    const timer = setTimeout(stop, Math.max(0, since + CONNECT_WAIT_MS - Date.now()));
    return () => {
      window.removeEventListener("focus", back);
      clearTimeout(timer);
    };
  }, [since, done, stop, load]);
  return links ? { available: links.available.includes("startgg"), linked } : undefined;
};

/**
 * Connect (opens start.gg's sign-in in the browser) and Disconnect, and whether a connect is waiting. Disconnect is
 * asked about first, by whoever calls it (components/connections/unlink_dialog.tsx).
 */
export const useStartggLinkActions = () => {
  const queryClient = useQueryClient();
  const { showError } = useToasts();
  const uid = useAccount((s) => s.user?.uid);
  const linkStartgg = useConnections((s) => s.linkStartgg);
  const unlink = useConnections((s) => s.unlink);
  const waiting = useConnectWait((s) => s.since != null);
  const start = useConnectWait((s) => s.start);
  const stop = useConnectWait((s) => s.stop);
  return {
    waiting,
    connect: async () => {
      start();
      try {
        await linkStartgg();
      } catch (err) {
        stop();
        showError(err);
      }
    },
    disconnect: async () => {
      try {
        await unlink("startgg");
      } catch (err) {
        showError(err);
      } finally {
        await queryClient.invalidateQueries({ queryKey: ["profile", uid] });
      }
    },
  };
};
