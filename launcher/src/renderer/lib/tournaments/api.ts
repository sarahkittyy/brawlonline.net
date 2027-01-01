import type {
  BetaLists,
  EventSettings,
  PlayedSet,
  PlayerAction,
  SetAction,
  StaffRole,
  Tournament,
  TournamentChatLine,
  TournamentChatPage,
  TournamentList,
  TournamentThread,
  TournamentUnread,
} from "@accounts/tournament_types";

import { useAccount } from "@/lib/hooks/use_account";

type Method = "GET" | "POST" | "PUT" | "DELETE";

/** The logged-in account with online play set up, or null: reads then go without a session. */
function activeUid(): string | null {
  const { user, userData } = useAccount.getState();
  return user && userData?.playKey ? user.uid : null;
}

function call<T>(method: Method, path: string, body?: unknown): Promise<T> {
  return window.launcher.accounts.tournament<T>(activeUid(), method, path, body);
}

const t = (code: string) => `/v1/tournaments/${encodeURIComponent(code)}`;

/**
 * The tournaments API (docs/design/tournaments.md §16, §17) for the logged-in account. Every call that changes a
 * tournament answers with its new view.
 */
export const tournamentApi = {
  list: () => call<TournamentList>("GET", "/v1/tournaments"),
  get: (code: string) => call<Tournament>("GET", t(code)),
  /** What of tournaments this launcher has open: the server tells it when that changes, on the social stream. */
  watch: (open: { code?: string; list?: boolean }) => call<void>("POST", "/v1/tournaments/watch", open),
  /** The tournaments' sets among these matches (their ids; at most 500), by match id. */
  playedSets: (matches: readonly string[]) =>
    call<{ matches: Record<string, PlayedSet> }>("POST", "/v1/tournaments/matches", { matches }),
  create: (name: string) => call<Tournament>("POST", "/v1/tournaments", { name }),
  update: (
    code: string,
    details: { name?: string; description?: string; startsAt?: string | null; listed?: boolean },
  ) => call<Tournament>("PUT", t(code), details),
  remove: (code: string) => call<void>("DELETE", t(code)),
  setState: (code: string, to: "open" | "cancelled") => call<Tournament>("POST", `${t(code)}/state`, { to }),
  setStaff: (code: string, uid: string, role: StaffRole) =>
    call<Tournament>("PUT", `${t(code)}/staff/${uid}`, { role }),
  removeStaff: (code: string, uid: string) => call<Tournament>("DELETE", `${t(code)}/staff/${uid}`),
  addEvent: (code: string, settings: Partial<EventSettings>) =>
    call<Tournament>("POST", `${t(code)}/events`, { settings }),
  /** `settings` whole: the server takes what is missing from its defaults, not from the event. */
  updateEvent: (code: string, event: number, change: { name?: string; settings?: EventSettings }) =>
    call<Tournament>("PUT", `${t(code)}/events/${event}`, change),
  removeEvent: (code: string, event: number) => call<Tournament>("DELETE", `${t(code)}/events/${event}`),
  setEventState: (code: string, event: number, to: "registration" | "check-in" | "running") =>
    call<Tournament>("POST", `${t(code)}/events/${event}/state`, { to }),
  setSeeds: (code: string, event: number, order: string[]) =>
    call<Tournament>("PUT", `${t(code)}/events/${event}/seeds`, { order }),
  player: (code: string, event: number, uid: string, action: PlayerAction) =>
    call<Tournament>("POST", `${t(code)}/events/${event}/players/${uid}`, action),
  /** `seen`: the set's own `seen`, for an act of the staff: refused when the set is not that any more. */
  set: (code: string, event: number, set: number, action: SetAction, seen?: string) =>
    call<Tournament>("POST", `${t(code)}/events/${event}/sets/${set}${seen ? `?seen=${seen}` : ""}`, action),
  /** The start.gg or parry.gg tournament it is played from (tournaments.md §21); null: ours alone again. */
  setPlatform: (code: string, platform: "startgg" | "parry" | null, address: string) =>
    call<Tournament>("PUT", `${t(code)}/platform`, { platform, address }),
  /** Which event of the linked tournament there an event here is played from (tournaments.md §7.3); null: none. */
  linkEvent: (code: string, event: number, address: string | null) =>
    call<Tournament>("PUT", `${t(code)}/events/${event}/platform`, { event: address }),
  /** Reads the platform now. */
  checkPlatform: (code: string) => call<Tournament>("POST", `${t(code)}/platform/check`),
  /** A TO says which account someone signed up there is, for this tournament; null takes it back. */
  matchPerson: (code: string, id: string, player: string | null) =>
    call<Tournament>("PUT", `${t(code)}/platform/match`, { id, player }),
  fixPlatform: (code: string, what: "question") => call<Tournament>("POST", `${t(code)}/platform/fix`, { what }),
  setFeatured: (code: string, featured: boolean) =>
    call<Tournament>("PUT", `/v1/admin/tournaments/${encodeURIComponent(code)}/featured`, { featured }),
  /** An admin account's: who is in the closed beta, and who creates tournaments in it ("TOs"). */
  beta: () => call<BetaLists>("GET", "/v1/admin/tournaments/beta"),
  setBeta: (list: keyof BetaLists, uid: string, on: boolean) =>
    call<BetaLists>(on ? "PUT" : "DELETE", `/v1/admin/tournaments/beta/${list}/${uid}`),
  chat: (code: string, before?: number) =>
    call<TournamentChatPage>("GET", `${t(code)}/chat${before != null ? `?before=${before}` : ""}`),
  say: (code: string, text: string) => call<TournamentChatLine>("POST", `${t(code)}/chat`, { text }),
  pin: (code: string, id: number, pinned: boolean) => call<unknown>("PUT", `${t(code)}/chat/${id}`, { pinned }),
  removeLine: (code: string, id: number) => call<void>("DELETE", `${t(code)}/chat/${id}`),
  threads: (code: string) => call<{ threads: TournamentThread[] }>("GET", `${t(code)}/threads`),
  thread: (code: string, uid: string, before?: number) =>
    call<TournamentChatPage>("GET", `${t(code)}/threads/${uid}${before != null ? `?before=${before}` : ""}`),
  sayToStaff: (code: string, uid: string, text: string, about?: { event: number; set: number }) =>
    call<TournamentChatLine>("POST", `${t(code)}/threads/${uid}`, { text, ...about }),
  setChat: (code: string, event: number, set: number) =>
    call<TournamentChatPage>("GET", `${t(code)}/events/${event}/sets/${set}/chat`),
  sayInSet: (code: string, event: number, set: number, text: string) =>
    call<TournamentChatLine>("POST", `${t(code)}/events/${event}/sets/${set}/chat`, { text }),
  markRead: (code: string, chat: string, last: number) => call<void>("PUT", `${t(code)}/read`, { chat, last }),
  /** What waits for the player over all their tournaments (and `code`, for an admin account on its page). */
  unread: (code?: string) =>
    call<{ tournaments: TournamentUnread[] }>(
      "GET",
      `/v1/tournaments/chats/unread${code ? `?code=${encodeURIComponent(code)}` : ""}`,
    ),
};

/** A refusal the player was told of already, in a popup: nothing is left to show. */
export class SaidError extends Error {}

/** The server's sentence for a failed call (the launcher shows it by the control that sent it). */
export function errorText(err: unknown): string {
  if (err instanceof SaidError) {
    return "";
  }
  return err instanceof Error ? err.message : String(err);
}
