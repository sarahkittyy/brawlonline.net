import type { LinkRequest, Links, PlatformName } from "@accounts/tournament_types";
import { create } from "zustand";

import { useAccount } from "@/lib/hooks/use_account";

type Method = "GET" | "POST" | "DELETE";

/** The logged-in account with online play set up, or null: there is nothing to link then. */
function activeUid(): string | null {
  const { user, userData } = useAccount.getState();
  return user && userData?.playKey ? user.uid : null;
}

function call(method: Method, path: string, body?: unknown): Promise<Links> {
  return window.launcher.accounts.tournament<Links>(activeUid(), method, `/v1/me/links${path}`, body);
}

/** A platform as people call it. A name, so it is not a message. */
export function platformName(platform: PlatformName | string): string {
  return platform === "parry" ? "parry.gg" : "start.gg";
}

/** Called after the account's links changed: the tournaments read again say who the player is in each. */
let onChanged: (() => void) | undefined;
export function onLinksChanged(listener: () => void) {
  onChanged = listener;
}

/**
 * The account's connections (docs/design/tournaments.md §21): its links to start.gg and parry.gg, and the parry.gg
 * users who say they are this account, each waiting for its Yes or No. Read when the account logs in and whenever
 * the server says they changed; a request's card can be put away for this run of the launcher (`hidden`), and is
 * back at the next start.
 */
export const useConnections = create<{
  links: Links | null;
  /** Requests whose card was closed with its X, until the launcher is next opened. */
  hidden: number[];
  /** The request whose "Is this you?" is open. */
  asking: number | null;
  load: () => Promise<void>;
  hide: (id: number) => void;
  ask: (id: number | null) => void;
  answer: (id: number, yes: boolean) => Promise<void>;
  resetDeclined: () => Promise<void>;
  unlink: (platform: PlatformName) => Promise<void>;
  /** Opens start.gg's consent page in the browser; the server says when the link is made. */
  linkStartgg: (manage?: boolean) => Promise<void>;
}>((set, get) => {
  const took = (answer: Links) => {
    // (A server from before the requests answers with the links alone.)
    const links: Links = { ...answer, requests: answer.requests ?? [], declined: answer.declined ?? 0 };
    const known = new Set((get().links?.requests ?? []).map((r) => r.id));
    const fresh = get().links != null && links.requests.some((r) => !known.has(r.id));
    set({ links });
    if (fresh) {
      // (Loaded when first needed: the sounds read the settings.)
      void import("@/lib/social/sounds").then(({ playSound }) => playSound("invite"));
    }
    onChanged?.();
  };
  return {
    links: null,
    hidden: [],
    asking: null,
    load: async () => {
      if (activeUid() == null) {
        set({ links: null, asking: null });
        return;
      }
      try {
        took(await call("GET", ""));
      } catch {
        // An older server, or none: there are no connections to show.
      }
    },
    hide: (id) => set((s) => ({ hidden: [...s.hidden.filter((h) => h !== id), id] })),
    ask: (id) => set({ asking: id }),
    answer: async (id, yes) => {
      took(await call("POST", `/requests/${id}`, { yes }));
      set({ asking: null });
    },
    resetDeclined: async () => {
      // They are asked again: their cards too.
      set({ hidden: [] });
      took(await call("POST", "/parry/reset"));
    },
    unlink: async (platform) => took(await call("DELETE", `/${platform}`)),
    linkStartgg: async (manage = false) => {
      const answer = (await window.launcher.accounts.tournament<{ url: string }>(
        activeUid(),
        "POST",
        "/v1/me/links/startgg",
        { manage },
      )) as { url: string };
      await window.launcher.shell.openExternal(answer.url);
    },
  };
});

/** The requests whose card shows: the ones not put away. */
export function shownRequests(links: Links | null, hidden: number[]): LinkRequest[] {
  return (links?.requests ?? []).filter((r) => !hidden.includes(r.id));
}
