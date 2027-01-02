import type {
  BracketSet,
  Tournament,
  TournamentEvent,
  TournamentList,
  TournamentNotice,
} from "@accounts/tournament_types";
import { useEffect } from "react";
import { create } from "zustand";
import { combine } from "zustand/middleware";

import { useAccount } from "@/lib/hooks/use_account";
import { useSocial } from "@/lib/social/use_social";

import { errorText, SaidError, tournamentApi } from "./api";
import { isNotInBeta, rememberShown, showBetaPopup, wasShown } from "./beta";
import { clearChats, onChatNotice, refreshUnreadSoon } from "./chat";
import { cardOfNotice, useTournamentNotifications } from "./notifications";

/**
 * The server tells the launcher when something it shows changed (`watch`, {@link onTournamentNotice}), so nothing is
 * asked again and again. Only without the social stream that carries it (logged out, the connection lost, a second
 * launcher on the account) is a page that is open read again this often.
 */
const NO_STREAM_POLL_MS = 30_000;
/** How often the corner's cards are looked at again for the time alone (check-in is soon): nothing is asked. */
const NEWS_MS = 30_000;
/** What was read this lately is not read again because the stream came. */
const JUST_READ_MS = 3000;
/** The player's own running tournaments read for the sidebar's called set: at most this many. */
const MAX_OWN = 6;

type Read = {
  view?: Tournament;
  /** The server's clock minus this computer's, in seconds, when `view` came. */
  skew: number;
  error?: string;
  /** A read is on its way. */
  loading: boolean;
};

const emptyRead: Read = { skew: 0, loading: false };

/** The list's reads by when they were asked for: an answer that a newer one has overtaken says nothing. */
let listAsked = 0;
/** When the list came last. */
let listReadAt = 0;

type AccountState = ReturnType<typeof useAccount.getState>;

/** The logged-in account with online play set up: whose session the server is asked with. */
const sessionUid = ({ user, userData }: AccountState) => (user && userData?.playKey ? user.uid : undefined);

/**
 * Logged in, but the account's data is not there: on its way as the launcher starts, or its server did not answer.
 * Asked now the list would go without a session, and the answer to a stranger is that there are no tournaments.
 */
const sessionPending = ({ user, userData }: AccountState) => user != null && userData == null;

/**
 * Every tournament the launcher has read (docs/design/tournaments-ui.md §5), by code, and the list. A page reads
 * its tournament when it opens, after each act (the act's answer is the new view) and on each notice from the social
 * stream.
 */
export const useTournaments = create(
  combine(
    {
      reads: {} as Record<string, Read>,
      list: null as TournamentList | null,
      listError: undefined as string | undefined,
    },
    (set, get) => ({
      /** A view an act answered with, or a read's. */
      put: (view: Tournament) =>
        set((s) => ({
          reads: {
            ...s.reads,
            [view.code]: { view, skew: view.now - Date.now() / 1000, loading: false },
          },
        })),
      refresh: async (code: string) => {
        const before = get().reads[code] ?? emptyRead;
        set((s) => ({
          reads: { ...s.reads, [code]: { ...before, loading: true } },
        }));
        try {
          const view = await tournamentApi.get(code);
          set((s) => ({
            reads: { ...s.reads, [code]: { view, skew: view.now - Date.now() / 1000, loading: false } },
          }));
        } catch (err) {
          set((s) => ({
            reads: { ...s.reads, [code]: { ...(s.reads[code] ?? emptyRead), loading: false, error: errorText(err) } },
          }));
        }
      },
      forget: (code: string) =>
        set((s) => {
          const reads = { ...s.reads };
          delete reads[code];
          return { reads };
        }),
      refreshList: async () => {
        if (sessionPending(useAccount.getState())) {
          // (useOwnTournaments asks once the account's data is there.)
          return;
        }
        const uid = sessionUid(useAccount.getState());
        const asked = ++listAsked;
        try {
          const list = await tournamentApi.list();
          if (asked === listAsked) {
            listReadAt = Date.now();
            set({ list, listError: undefined });
            if (uid) {
              rememberShown(uid, list.visible !== false);
            }
            useTournamentNotifications.getState().fromList(list);
          }
        } catch (err) {
          if (asked === listAsked) {
            set({ listError: errorText(err) });
          }
        }
      },
      clear: () => {
        listAsked++;
        listReadAt = 0;
        set({ reads: {}, list: null, listError: undefined });
      },
    }),
  ),
);

// ---- what the launcher has open

/** The pages that show: each tournament's code, and the list. */
const open = { codes: [] as string[], lists: 0 };
let told: ReturnType<typeof setTimeout> | undefined;

const streamOn = () => useSocial.getState().state.status === "online";

/** Says to the server what is open, once what opens and closes together has. */
function tellOpen() {
  told ??= setTimeout(() => {
    told = undefined;
    if (streamOn()) {
      const code = open.codes[open.codes.length - 1];
      // (Refused, or the stream went meanwhile: said again when it is back.)
      tournamentApi.watch({ ...(code && { code }), ...(open.lists > 0 && { list: true }) }).catch(() => undefined);
    }
  }, 0);
}

function useOpen(code: string | null) {
  useEffect(() => {
    if (code) {
      open.codes.push(code);
    } else {
      open.lists++;
    }
    tellOpen();
    return () => {
      if (code) {
        open.codes.splice(open.codes.lastIndexOf(code), 1);
      } else {
        open.lists--;
      }
      tellOpen();
    };
  }, [code]);
}

/** The social stream is there (again): what was not told meanwhile is read, and what is open is said anew. */
export function onStreamOnline() {
  if (open.codes.length > 0 || open.lists > 0) {
    tellOpen();
  }
  if (Date.now() - listReadAt > JUST_READ_MS) {
    void refreshOwnTournaments();
    open.codes.forEach(refreshSoon);
    refreshUnreadSoon();
  }
}

/** Reads on their way because of a notice; true: told again meanwhile, so one more goes after it. */
const reading = new Map<string, boolean>();

function refreshSoon(code: string) {
  if (reading.has(code)) {
    reading.set(code, true);
    return;
  }
  reading.set(code, false);
  void useTournaments
    .getState()
    .refresh(code)
    .finally(() => {
      const again = reading.get(code);
      reading.delete(code);
      if (again) {
        refreshSoon(code);
      }
    });
}

/** Whether the player is in the beta, or may create tournaments, changed. */
async function onAccess() {
  await refreshOwnTournaments();
  if (useTournaments.getState().list?.visible === false) {
    useTournaments.setState({ reads: {} });
    clearChats();
    return;
  }
  onStreamOnline();
}

/** A notice from the social stream: the tournament is read again (chat lines go to the chat windows). */
export function onTournamentNotice(notice: TournamentNotice) {
  const store = useTournaments.getState();
  if (notice.change === "access") {
    void onAccess();
    return;
  }
  if (store.list?.visible === false) {
    // (Not in the beta, or not any more.)
    return;
  }
  if (notice.change === "list") {
    void store.refreshList();
    return;
  }
  if (notice.change === "chat") {
    onChatNotice(notice);
    return;
  }
  if (notice.change === "disputed" || notice.change === "objected" || notice.change === "needs") {
    // A set needs a TO: the tournament's tab in the chat bar counts it.
    refreshUnreadSoon();
  }
  if (notice.change === "changed" || notice.change === "needs") {
    if (notice.change === "changed" || store.reads[notice.code]) {
      refreshSoon(notice.code);
    }
    return;
  }
  const read = store.refresh(notice.code);
  if (notice.change !== "called" && notice.change !== "disputed" && notice.change !== "objected") {
    // (Entered, taken out, a team now, started...: the list's own part changes with it.)
    void store.refreshList();
  }
  const card = cardOfNotice(notice);
  if (card) {
    void read.then(() => {
      // A player called to a set as the event starts has that set's card, which says more.
      if (card.change !== "started" || !calledIn(useTournaments.getState().reads, card.code, card.event)) {
        useTournamentNotifications.getState().push(card);
      }
    });
  }
}

/** The player's own running tournaments, read for the called set in the sidebar (on every page). */
export async function refreshOwnTournaments() {
  if (sessionPending(useAccount.getState())) {
    return;
  }
  const store = useTournaments.getState();
  await store.refreshList();
  const running = (useTournaments.getState().list?.mine ?? []).filter((t) => t.phase === "running");
  await Promise.all(running.slice(0, MAX_OWN).map((t) => store.refresh(t.code)));
}

/** The account that what is read belongs to; null before the first. */
let readFor: string | undefined | null = null;

/**
 * Keeps the player's own running tournaments read while logged in (mounted once, in the sidebar). The sidebar goes
 * while Settings is open and comes back after it: what was read stays, and only another account starts anew.
 */
export function useOwnTournaments() {
  const user = useAccount((s) => s.user?.uid);
  const uid = useAccount(sessionUid);
  const pending = useAccount(sessionPending);
  useEffect(() => {
    if (readFor !== user) {
      readFor = user;
      useTournaments.getState().clear();
      useTournamentNotifications.getState().start(user);
    }
  }, [user]);
  useEffect(() => {
    if (pending) {
      return;
    }
    // Once: it says whether the Tournaments page shows. From here on the server says when to ask again.
    void (uid ? refreshOwnTournaments() : useTournaments.getState().refreshList());
    const timer = setInterval(() => {
      const list = useTournaments.getState().list;
      if (uid && list && list.mine.length > 0) {
        useTournamentNotifications.getState().fromList(list);
      }
    }, NEWS_MS);
    return () => clearInterval(timer);
  }, [user, uid, pending]);
}

/**
 * Whether the sidebar shows the Tournaments page: as the list says once it has come (tournaments.md §12.1). Until
 * then as it was for this account the last time, so it is there at once for a player who has it, and one it is hidden
 * from never sees it flash.
 */
export function useTournamentsShown(): boolean {
  const shown = useTournaments((s) => (s.list ? s.list.visible !== false : null));
  const user = useAccount((s) => s.user?.uid);
  return shown ?? (user != null && wasShown(user));
}

/** Reads an open page again now and then, while nothing tells the launcher that it changed. */
function useReadWithoutStream(read: () => void, key: string) {
  const online = useSocial((s) => s.state.status === "online");
  useEffect(() => {
    if (online) {
      return;
    }
    const timer = setInterval(() => document.visibilityState === "visible" && read(), NO_STREAM_POLL_MS);
    return () => clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [online, key]);
}

/** One tournament, read as it opens and when the server says that it changed. */
export function useTournament(code: string): Read {
  const read = useTournaments((s) => s.reads[code]) ?? emptyRead;
  const uid = useAccount((s) => s.user?.uid);
  useEffect(() => {
    void useTournaments.getState().refresh(code);
  }, [code, uid]);
  useOpen(code);
  useReadWithoutStream(() => void useTournaments.getState().refresh(code), code);
  return read;
}

/** The list, read as its page opens and when the server says that it changed. */
export function useTournamentList() {
  const list = useTournaments((s) => s.list);
  const error = useTournaments((s) => s.listError);
  const uid = useAccount((s) => s.user?.uid);
  useEffect(() => {
    void useTournaments.getState().refreshList();
  }, [uid]);
  useOpen(null);
  useReadWithoutStream(() => void useTournaments.getState().refreshList(), "");
  return { list, error };
}

/** A set the player is called to, in any tournament the launcher has read. */
export type CalledSet = { tournament: Tournament; event: TournamentEvent; set: BracketSet; slot: 0 | 1; skew: number };

export function calledSets(reads: Record<string, Read>): CalledSet[] {
  const called: CalledSet[] = [];
  for (const read of Object.values(reads)) {
    const tournament = read.view;
    if (!tournament || tournament.state !== "open") {
      continue;
    }
    for (const event of tournament.events) {
      const mine = event.you?.set;
      const set = mine && event.bracket?.sets.find((s) => s.id === mine.id);
      if (mine && set && set.status === "ready") {
        called.push({ tournament, event, set, slot: mine.slot, skew: read.skew });
      }
    }
  }
  return called;
}

/** Whether the player is called to a set of that event. */
export function calledIn(reads: Record<string, Read>, code: string, event: number): boolean {
  return calledSets(reads).some((c) => c.tournament.code === code && c.event.event === event);
}

/**
 * Tells the player of the sets they are called to, each time they are asked to play one (`calledAt`: called, called
 * again, let go from a hold). Not of one they are in already: a launcher that opens in the middle of a set.
 */
const toldCalls = new Map<string, number>();

export function tellCalled(called: CalledSet[]) {
  const live = new Set<string>();
  for (const { tournament, event, set, slot } of called) {
    const id = `called/${tournament.code}/${event.event}/${set.id}`;
    const at = set.live?.calledAt ?? 0;
    const owed = set.live?.players[slot]?.owed ?? null;
    live.add(id);
    const before = toldCalls.get(id);
    if (before === at) {
      continue;
    }
    toldCalls.set(id, at);
    if (owed === "answer" || (before != null && owed != null)) {
      useTournamentNotifications.getState().push({
        id,
        version: String(at),
        change: "called",
        code: tournament.code,
        name: tournament.name,
        event: event.event,
        set: set.id,
        owed,
      });
    }
  }
  for (const id of toldCalls.keys()) {
    if (!live.has(id)) {
      toldCalls.delete(id);
    }
  }
}

/**
 * Runs an act and takes its answer as the tournament's new view; throws the server's sentence. A player who is not in
 * the beta is said in a popup of its own.
 */
export async function act(call: Promise<Tournament>): Promise<Tournament> {
  const view = await call.catch((err) => {
    if (isNotInBeta(err)) {
      showBetaPopup("not-in-beta");
      throw new SaidError("");
    }
    throw err;
  });
  useTournaments.getState().put(view);
  if (view.events.some((e) => e.you?.entry != null || e.you?.note || (e.you?.askedBy.length ?? 0) > 0)) {
    // Where the player stands may have changed with it: the corner's cards follow the list.
    void useTournaments.getState().refreshList();
  }
  return view;
}
