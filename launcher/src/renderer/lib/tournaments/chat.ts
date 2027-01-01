import type {
  TournamentChatLine,
  TournamentNotice,
  TournamentThread,
  TournamentUnread,
} from "@accounts/tournament_types";
import { create } from "zustand";

import { errorText, tournamentApi } from "./api";

/**
 * A tournament's chats in the launcher's chat bar (docs/design/tournaments-ui.md §2; tournaments.md §17): the
 * tournament's room, a player's thread with the staff ("Ask TOs"), and a set's chat (its players and the staff). All
 * are the server's (relayed and stored by accounts), unlike the DMs beside them.
 *
 * On a tournament's page its chats are tabs, each with its count of lines not read, and one window is open at a time.
 * On every other page a tournament is one tab, there while something in it waits for the player ({@link homeTabs}).
 * What was read is kept by the server, so it is the same on every computer.
 */
export type TournamentChatTab = {
  key: string;
  code: string;
  /** Which of the tournament's chats, as the server names it: `room`, `@<uid>`, `<event>/<set>`. */
  chat: string;
  /** The player whose thread with the staff this is; null for the others. */
  thread: string | null;
  /** The set whose chat this is. */
  set: { event: number; set: number } | null;
  /** The room's and a thread's; a set's is named by its players where it is drawn. */
  title: string;
  /** The page's own tabs stay; one that was opened can be closed. */
  pinned: boolean;
};

export type ChatPage = {
  code: string;
  name: string;
  /** The viewer, when logged in. */
  uid?: string;
  /** On the tournament's staff: they read every thread, pin lines and take a line down. */
  staff: boolean;
  /** Entered in one of its events: "Ask TOs" is there for them. */
  entered: boolean;
  /** May write in the room: an entrant, staff, or an admin account. */
  canPost: boolean;
};

export const ROOM = "room";
export const threadChat = (uid: string) => `@${uid}`;
export const setChat = (event: number, set: number) => `${event}/${set}`;
export const chatKey = (code: string, chat: string) => `${code}:${chat}`;
export const roomKey = (code: string) => chatKey(code, ROOM);
export const threadKey = (code: string, uid: string) => chatKey(code, threadChat(uid));

/**
 * How often the chats of the page are read again while there is no social stream, which tells a line as it is written
 * (the connection lost, or a second launcher on the account: the stream belongs to one).
 */
export const CHAT_POLL_MS = 20_000;
/** Lines told one after another are read about once. */
const UNREAD_AFTER_MS = 250;

type State = {
  page: ChatPage | null;
  /** The chats opened on the page beside its own (threads, by the staff; sets), and the ones something came in. */
  extra: { chat: string; title: string }[];
  /** The one window that is open, by its tab's key. */
  open: string | null;
  lines: Record<string, TournamentChatLine[]>;
  /** The room's pinned lines, by tournament. */
  pins: Record<string, TournamentChatLine[]>;
  /** The id of the last line read, by chat; absent: none yet, or not known yet. */
  read: Record<string, number>;
  /** Where the window opened: the last line read then, so it starts at the first one after it. */
  openedAt: number;
  /** For the staff: the players who wrote to them, the latest first (the Staff tab's list). */
  threadList: TournamentThread[];
  /** The set the next line of a thread is about (opened from a set's panel). */
  about: Record<string, { event: number; set: number } | undefined>;
  errors: Record<string, string | undefined>;
  /** What waits for the player, by tournament, as the server said last; null before it did. */
  unread: TournamentUnread[] | null;
  /** What of it the player has seen: they were on the tournament's page, or put its tab away. */
  seen: Record<string, true>;
  /** The newest line of a chat when its tab was closed: it comes back with a newer one. */
  closed: Record<string, number>;
};

const EMPTY: State = {
  page: null,
  extra: [],
  open: null,
  lines: {},
  pins: {},
  read: {},
  openedAt: 0,
  threadList: [],
  about: {},
  errors: {},
  unread: null,
  seen: {},
  closed: {},
};

export const useTournamentChat = create<State>(() => EMPTY);

const get = useTournamentChat.getState;
const set = useTournamentChat.setState;

function tabOf(code: string, chat: string, title: string, pinned: boolean): TournamentChatTab {
  const thread = chat.startsWith("@") ? chat.slice(1) : null;
  const parts = thread == null && chat !== ROOM ? chat.split("/").map(Number) : null;
  return {
    key: chatKey(code, chat),
    code,
    chat,
    thread,
    set: parts ? { event: parts[0]!, set: parts[1]! } : null,
    title,
    pinned,
  };
}

/** The page's tabs: the room; for a player the thread with the staff; then what was opened or came in. */
export function chatTabs(state: State): TournamentChatTab[] {
  const page = state.page;
  if (!page) {
    return [];
  }
  const tabs = [tabOf(page.code, ROOM, page.name, true)];
  // "Ask TOs" is its entrants', and whoever wrote to the staff before (someone who was taken out).
  const own = page.uid && !page.staff ? threadChat(page.uid) : null;
  if (own && (page.entered || (state.lines[chatKey(page.code, own)]?.length ?? 0) > 0)) {
    tabs.push(tabOf(page.code, own, "", true));
  }
  for (const { chat, title } of state.extra) {
    if (chat !== own) {
      const name = title || state.threadList.find((t) => threadChat(t.uid) === chat)?.displayName;
      tabs.push(tabOf(page.code, chat, chat === threadChat(page.uid ?? "") ? "" : name ?? "", false));
    }
  }
  return tabs;
}

/** What waits in one tournament, less what was read here since the server said it. */
function waitingIn(state: State, code: string) {
  const at = state.unread?.find((t) => t.code === code);
  return {
    chats: (at?.chats ?? []).filter((c) => c.last > (state.read[chatKey(code, c.chat)] ?? 0)),
    needs: at?.needs ?? [],
  };
}

/** The lines of a chat that wait for the player. */
export function unreadOf(state: State, key: string): number {
  const code = key.slice(0, key.indexOf(":"));
  const chat = key.slice(code.length + 1);
  if (chat !== ROOM) {
    return waitingIn(state, code).chats.find((c) => c.chat === chat)?.unread ?? 0;
  }
  // The room is counted on its page alone, for those who talk in it.
  if (!state.page?.canPost) {
    return 0;
  }
  const last = state.read[key] ?? 0;
  return (state.lines[key] ?? []).filter((l) => l.id > last && l.from.uid !== state.page?.uid).length;
}

/** For the staff: the players' threads that wait for them (the Staff tab's count). */
export function unreadThreads(state: State): number {
  const page = state.page;
  return page?.staff ? waitingIn(state, page.code).chats.filter((c) => c.chat.startsWith("@")).length : 0;
}

// ---- outside the tournament's page

export type HomeTab = { code: string; name: string; count: number; event: number | null };

type Item = { id: string; event: number | null; count: number };

/** What waits in a tournament, a chat or a set that needs a TO each, named so that a new line is a new one. */
function itemsOf(state: State, code: string): Item[] {
  const { chats, needs } = waitingIn(state, code);
  return [
    ...needs.map((n) => ({ id: `${code}:${n.why}/${n.event}/${n.set}`, event: n.event, count: 1 })),
    ...chats.map((c) => ({
      id: `${chatKey(code, c.chat)}:${c.last}`,
      event: c.chat.startsWith("@") ? null : Number(c.chat.split("/")[0]),
      count: c.unread,
    })),
  ];
}

/**
 * The tournaments that have a tab in the chat bar though their page does not show: something in them waits for the
 * player that they have not seen. The count is of all that waits, as the page will show it.
 */
export function homeTabs(state: State): HomeTab[] {
  return (state.unread ?? []).flatMap((t) => {
    const items = itemsOf(state, t.code);
    if (t.code === state.page?.code || items.every((i) => state.seen[i.id])) {
      return [];
    }
    const count = items.reduce((sum, i) => sum + i.count, 0);
    // Opens on the event of the first thing that is in one.
    return [{ code: t.code, name: t.name, count, event: items.find((i) => i.event != null)?.event ?? null }];
  });
}

/** The player went to the tournament, or put its tab away: its tab comes back with the next thing. */
export function seeTournament(code: string) {
  const fresh = itemsOf(get(), code).filter((i) => !get().seen[i.id]);
  if (fresh.length > 0) {
    set((s) => ({ seen: { ...s.seen, ...Object.fromEntries(fresh.map((i) => [i.id, true as const])) } }));
  }
}

/** The page's tournament is seen while the launcher is looked at. */
export function seePage() {
  const page = get().page;
  if (page && document.hasFocus()) {
    seeTournament(page.code);
  }
}

let unreadTimer: ReturnType<typeof setTimeout> | undefined;

/** Reads what waits soon: a line came, a set's players disagree. */
export function refreshUnreadSoon() {
  unreadTimer ??= setTimeout(() => {
    unreadTimer = undefined;
    void refreshUnread();
  }, UNREAD_AFTER_MS);
}

/** Reads what waits for the player over all their tournaments, with a sound for what is new. */
export async function refreshUnread() {
  const page = get().page;
  let answer: TournamentUnread[];
  try {
    answer = (await tournamentApi.unread(page?.staff ? page.code : undefined)).tournaments;
  } catch {
    // (Hidden from this player, or the server is away: what was read last stands.)
    return;
  }
  const before = get().unread;
  const known = new Set((before ?? []).flatMap((t) => itemsOf(get(), t.code).map((i) => i.id)));
  set({ unread: answer });
  addTabs();
  // A line, or an absent player. (A dispute and an objection have their card's sound.)
  const isNew = answer
    .flatMap((t) => itemsOf(get(), t.code))
    .some((i) => !known.has(i.id) && !/:(disputed|objected)\//.test(i.id) && !isOpen(i.id));
  seePage();
  if (before && isNew) {
    // (Loaded when first needed: the sounds read the settings, which this store does not need.)
    void import("@/lib/social/sounds").then(({ playSound }) => playSound("chat-message"));
  }
}

/** An item is of the window that is open and looked at. */
const isOpen = (id: string) => {
  const open = get().open;
  return open != null && document.hasFocus() && id.startsWith(`${open}:`);
};

/** On the page, a chat that something waits in gets its tab. */
function addTabs() {
  const state = get();
  const page = state.page;
  if (!page) {
    return;
  }
  const more = waitingIn(state, page.code).chats.filter(
    (c) =>
      !state.extra.some((e) => e.chat === c.chat) &&
      c.chat !== (page.staff ? null : threadChat(page.uid ?? "")) &&
      c.last > (state.closed[chatKey(page.code, c.chat)] ?? 0),
  );
  if (more.length > 0) {
    set({ extra: [...state.extra, ...more.map((c) => ({ chat: c.chat, title: "" }))] });
    if (more.some((c) => c.chat.startsWith("@") && !state.threadList.some((t) => threadChat(t.uid) === c.chat))) {
      // Whose thread it is comes with the list of them.
      void pollChat();
    }
  }
}

/** Another account, or none: nothing of the one before stays. */
export function clearChats() {
  set((s) => ({ ...EMPTY, page: s.page }));
}

// ---- the page's chats

/** The chat was looked at: everything in it so far is read. */
export function markRead(tab: TournamentChatTab) {
  const state = get();
  const lines = state.lines[tab.key] ?? [];
  const last = lines[lines.length - 1]?.id ?? 0;
  if (last <= (state.read[tab.key] ?? 0) || !state.page?.uid) {
    return;
  }
  set({ read: { ...state.read, [tab.key]: last } });
  // (Not stored: it counts again on the next start.)
  tournamentApi.markRead(tab.code, tab.chat, last).catch(() => undefined);
}

/** The tournament whose page shows (null: none): its tabs come and go with it. */
export function setChatPage(page: ChatPage | null) {
  const before = get().page;
  if (before?.code === page?.code && before?.uid === page?.uid) {
    set({ page });
    return;
  }
  set({ page, extra: [], open: null, threadList: [], about: {}, errors: {}, closed: {} });
  if (page) {
    seePage();
    void pollChat();
  }
  if (get().unread || page) {
    refreshUnreadSoon();
  }
}

/** Puts a page of lines in: what the page should have and does not was taken down meanwhile. */
const merge = (old: TournamentChatLine[] | undefined, page: TournamentChatLine[]) => {
  const first = page[0]?.id ?? 0;
  const last = page[page.length - 1]?.id ?? 0;
  const kept = (old ?? []).filter((l) => l.id < first || l.id > last);
  return [...kept, ...page].sort((a, b) => a.id - b.id);
};

export async function loadChat(tab: TournamentChatTab) {
  try {
    const page =
      tab.set != null
        ? await tournamentApi.setChat(tab.code, tab.set.event, tab.set.set)
        : tab.thread != null
        ? await tournamentApi.thread(tab.code, tab.thread)
        : await tournamentApi.chat(tab.code);
    set((s) => ({
      lines: { ...s.lines, [tab.key]: merge(s.lines[tab.key], page.messages) },
      pins: page.pinned ? { ...s.pins, [tab.code]: page.pinned } : s.pins,
      read: { ...s.read, [tab.key]: Math.max(s.read[tab.key] ?? 0, page.read ?? 0) },
      errors: { ...s.errors, [tab.key]: undefined },
    }));
    if (get().open === tab.key && document.hasFocus()) {
      markRead(tab);
    }
  } catch (err) {
    set((s) => ({ errors: { ...s.errors, [tab.key]: errorText(err) } }));
  }
}

/** Reads the page's chats again: its tabs (for their counts), and for the staff the players who wrote. */
export async function pollChat() {
  const page = get().page;
  if (!page) {
    return;
  }
  const tabs = chatTabs(get());
  if (page.uid && !page.staff && !tabs.some((t) => t.thread === page.uid)) {
    // Whether they wrote to the staff before.
    tabs.push(tabOf(page.code, threadChat(page.uid), "", true));
  }
  await Promise.all(tabs.map((tab) => loadChat(tab)));
  if (page.staff && page.uid) {
    try {
      const answer = await tournamentApi.threads(page.code);
      if (get().page?.code === page.code) {
        set({ threadList: answer.threads });
      }
    } catch {
      // The list stays as it was read last.
    }
  }
}

/** Opens a chat's window, in place of the one that was open, or closes it. */
export async function toggleChat(tab: TournamentChatTab, open?: boolean) {
  if (!(open ?? get().open !== tab.key)) {
    set((s) => (s.open === tab.key ? { open: null } : s));
    return;
  }
  if (get().lines[tab.key] == null) {
    // Never read here: where the player was in it comes with its lines.
    await loadChat(tab);
  }
  // It opens at the first line not read yet.
  set((s) => ({ open: tab.key, openedAt: s.read[tab.key] ?? 0 }));
  void loadChat(tab);
}

export function closeChat(tab: TournamentChatTab) {
  const lines = get().lines[tab.key] ?? [];
  set((s) => ({
    extra: s.extra.filter((e) => e.chat !== tab.chat),
    open: s.open === tab.key ? null : s.open,
    closed: { ...s.closed, [tab.key]: lines[lines.length - 1]?.id ?? 0 },
  }));
}

function openChat(code: string, chat: string, title: string) {
  const page = get().page;
  if (!page || page.code !== code) {
    return;
  }
  const key = chatKey(code, chat);
  const find = () => chatTabs(get()).find((t) => t.key === key);
  if (!find()) {
    set((s) => ({ extra: [...s.extra, { chat, title }] }));
  }
  const tab = find();
  if (tab) {
    void toggleChat(tab, true);
  }
}

/**
 * Opens a player's thread with the staff: the player's own (from a set's panel, with the set it is about), or for
 * staff any player's (the Staff tab's list, a player's menu) and, playing themselves, their own.
 */
export function openStaffThread(code: string, uid: string, about?: { event: number; set: number }, title?: string) {
  set((s) => ({ about: { ...s.about, [threadKey(code, uid)]: about } }));
  openChat(code, threadChat(uid), title ?? "");
}

/** Opens a set's chat, for its players and the staff (a set's panel). */
export function openSetChat(code: string, event: number, id: number) {
  openChat(code, setChat(event, id), "");
}

export async function sayInChat(tab: TournamentChatTab, text: string): Promise<string | undefined> {
  try {
    const line =
      tab.set != null
        ? await tournamentApi.sayInSet(tab.code, tab.set.event, tab.set.set, text)
        : tab.thread != null
        ? await tournamentApi.sayToStaff(tab.code, tab.thread, text, get().about[tab.key])
        : await tournamentApi.say(tab.code, text);
    set((s) => ({
      lines: { ...s.lines, [tab.key]: merge(s.lines[tab.key], [line]) },
      about: { ...s.about, [tab.key]: undefined },
      // (The server knows whoever writes in a chat has read it.)
      read: { ...s.read, [tab.key]: Math.max(s.read[tab.key] ?? 0, line.id) },
    }));
    if (get().page?.staff) {
      void pollChat();
    }
    return undefined;
  } catch (err) {
    return errorText(err);
  }
}

export async function pinLine(tab: TournamentChatTab, id: number, pinned: boolean): Promise<string | undefined> {
  try {
    await tournamentApi.pin(tab.code, id, pinned);
    await loadChat(tab);
    return undefined;
  } catch (err) {
    return errorText(err);
  }
}

/** A line is gone from a chat. */
function dropLine(code: string, chat: string, id: number) {
  const key = chatKey(code, chat);
  set((s) => ({
    lines: { ...s.lines, [key]: (s.lines[key] ?? []).filter((l) => l.id !== id) },
    pins: { ...s.pins, [code]: (s.pins[code] ?? []).filter((l) => l.id !== id) },
  }));
}

export async function removeLine(tab: TournamentChatTab, id: number): Promise<string | undefined> {
  try {
    await tournamentApi.removeLine(tab.code, id);
    dropLine(tab.code, tab.chat, id);
    return undefined;
  } catch (err) {
    return errorText(err);
  }
}

/** A line told on the social stream, or one taken down: into its chat, and what waits is read again. */
export function onChatNotice(notice: TournamentNotice) {
  const { page, open } = get();
  const chat = notice.chat ?? ROOM;
  const key = chatKey(notice.code, chat);
  if (page?.code === notice.code) {
    if (notice.removed != null) {
      dropLine(notice.code, chat, notice.removed);
    }
    // (A chat that was never read here is read whole when it is opened.)
    if (notice.message && get().lines[key] != null) {
      const message = notice.message;
      set((s) => ({ lines: { ...s.lines, [key]: merge(s.lines[key], [message]) } }));
    }
    if (open === key && document.hasFocus()) {
      const tab = chatTabs(get()).find((t) => t.key === key);
      if (tab) {
        markRead(tab);
      }
    }
    if (page.staff && chat.startsWith("@")) {
      void pollChat();
    }
  }
  if (chat !== ROOM) {
    refreshUnreadSoon();
  }
}
