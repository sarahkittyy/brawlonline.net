import type { TournamentList, TournamentNotice } from "@accounts/tournament_types";
import { create } from "zustand";

import type { CardChange, News } from "./news";
import { newsOfList } from "./news";

export type { CardChange } from "./news";

export type TournamentCard = News & {
  /** Made of where the player stands (`fromList`): it goes when that is no longer so. */
  standing?: boolean;
  /** A called set's: what its player owed when they were told. */
  owed?: "answer" | "ready";
};

/** The notices that make a card by themselves: what a tournament's list does not say. */
const BY_NOTICE: CardChange[] = ["started", "cancelled", "disputed", "objected", "reported"];

/** Cards that come at the same moment (the launcher opens, an event starts) sound once. */
const SOUND_GAP_MS = 1500;
/** How long a sound waits for the player's own sounds to be there, when the launcher has just opened. */
const SOUND_WAIT_MS = 20_000;
let lastSound = -Infinity;

/** The invite's sound, over an open game too: the launcher plays it, focused or not. */
function ping() {
  const now = Date.now();
  if (now - lastSound < SOUND_GAP_MS) {
    return;
  }
  lastSound = now;
  // (Loaded when first needed: the sounds read the settings, which the tournaments' store does not need.)
  void import("@/lib/social/sounds").then(({ playSoundWhenReady }) => playSoundWhenReady("invite", SOUND_WAIT_MS));
}

// What the player closed for good, kept over restarts: {"<account>": {"<id>": ["<version>", ...]}}.
const STORE = "TOURNAMENT_TOLD";
type Told = Record<string, string[]>;

function readTold(uid: string | undefined): Told {
  try {
    return (uid && JSON.parse(window.localStorage.getItem(STORE) ?? "{}")[uid]) || {};
  } catch {
    return {};
  }
}

function writeTold(uid: string | undefined, told: Told) {
  if (!uid) {
    return;
  }
  try {
    const all = JSON.parse(window.localStorage.getItem(STORE) ?? "{}");
    window.localStorage.setItem(STORE, JSON.stringify({ ...all, [uid]: told }));
  } catch {
    // (Told again with the next start.)
  }
}

const seenKey = (n: { id: string; version: string }) => `${n.id}@${n.version}`;

/**
 * What happened to the player in a tournament and what is next, shown in the corner like a game invite until they act
 * on it or close it: most of it from where they stand (`fromList`, news.ts),
 * so that a launcher that was closed when it happened tells them once it opens; a called set from its read
 * (called_box.tsx); the rest from the social stream's notices.
 */
export const useTournamentNotifications = create<{
  uid: string | undefined;
  cards: TournamentCard[];
  told: Told;
  /** Closed since the launcher opened: `id@version`. */
  closed: ReadonlySet<string>;
  /** A card, in its earlier self's place; with the sound, unless that one is still there. */
  push: (card: TournamentCard) => void;
  /** Brings the cards in line with where the player stands now. */
  fromList: (list: TournamentList, now?: number) => void;
  dismiss: (id: string) => void;
  /** Another account (or none): its own cards. */
  start: (uid: string | undefined) => void;
}>((set, get) => {
  const tell = (told: Told, news: News): Told =>
    told[news.id]?.includes(news.version) ? told : { ...told, [news.id]: [...(told[news.id] ?? []), news.version] };
  return {
    uid: undefined,
    cards: [],
    told: {},
    closed: new Set(),
    push: (card) => {
      const before = get().cards.find((c) => c.id === card.id);
      if (before?.version === card.version) {
        set((s) => ({ cards: s.cards.map((c) => (c === before ? card : c)) }));
        return;
      }
      set((s) => ({ cards: [...s.cards.filter((c) => c.id !== card.id), card] }));
      ping();
    },
    fromList: (list, now = Date.now()) => {
      const { news, told: passed } = newsOfList(list, now);
      const { uid, push } = get();
      const mine = new Set(list.mine.map((item) => item.code));
      const current = new Map(news.map((n) => [n.id, n]));
      let told = get().told;
      const before = told;
      // Forgotten: what is no longer so and could be again (a disqualification that was taken back, a place a
      // correction changed), and tournaments that are not theirs any more.
      for (const [id, versions] of Object.entries(told)) {
        const keep = versions.filter(
          (v) => mine.has(id.split("/")[1]!) && (!/^(out|place:\d+)$/.test(v) || current.get(id)?.version === v),
        );
        if (keep.length !== versions.length) {
          told = { ...told };
          delete told[id];
          if (keep.length > 0) {
            told[id] = keep;
          }
        }
      }
      for (const n of passed) {
        told = tell(told, n);
      }
      if (told !== before) {
        set({ told });
        writeTold(uid, told);
      }
      set((s) => {
        const cards = s.cards.filter((c) => !c.standing || current.has(c.id));
        return cards.length === s.cards.length ? s : { cards };
      });
      for (const n of news) {
        if (!told[n.id]?.includes(n.version) && !get().closed.has(seenKey(n))) {
          push({ ...n, standing: true });
        } else {
          // (Closed, or told on another day: an older card about the same goes too.)
          set((s) =>
            s.cards.some((c) => c.id === n.id && c.standing) ? { cards: s.cards.filter((c) => c.id !== n.id) } : s,
          );
        }
      }
    },
    dismiss: (id) => {
      const card = get().cards.find((c) => c.id === id);
      if (!card) {
        return;
      }
      const told = card.once ? tell(get().told, card) : get().told;
      set((s) => ({
        cards: s.cards.filter((c) => c.id !== id),
        closed: new Set(s.closed).add(seenKey(card)),
        told,
      }));
      if (card.once) {
        writeTold(get().uid, told);
      }
    },
    start: (uid) => set({ uid, cards: [], closed: new Set(), told: readTold(uid) }),
  };
});

/** A notice from the social stream that is a card by itself (the rest is in the list, or a called set's read). */
export function cardOfNotice(notice: TournamentNotice): TournamentCard | null {
  const change = notice.change as CardChange;
  if (!BY_NOTICE.includes(change)) {
    return null;
  }
  const event = notice.event ?? 0;
  return {
    id: change === "cancelled" ? `cancelled/${notice.code}` : [change, notice.code, event, notice.set ?? ""].join("/"),
    // (Each score somebody enters is told, one card a set.)
    version: change === "reported" ? String(Date.now()) : "",
    change,
    code: notice.code,
    name: notice.name,
    event,
    set: notice.set,
    once: change === "cancelled",
  };
}
