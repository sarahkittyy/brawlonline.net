import { useEffect, useId, useSyncExternalStore } from "react";

/**
 * One poll per list, however many parts of the page read it. react-query gives every `useQuery` with a
 * `refetchInterval` its own timer, and only fetches running at the same moment are shared: Play had eight users of the
 * room list, each fetching it every 4 s on its own clock, and each friend's picture in the rail read Twitch's streams
 * on its own minute (board card, 2026-12-15). Each user says how often it wants the list; the one asking most often
 * polls, the others read the same query without a timer, and when that one goes another takes over.
 */

type Wish = { id: string; ms: number };

const wishes = new Map<string, Wish[]>();
const listeners = new Map<string, Set<() => void>>();

function poller(key: string): string | null {
  let best: Wish | null = null;
  for (const w of wishes.get(key) ?? []) {
    if (best == null || w.ms < best.ms) {
      best = w;
    }
  }
  return best?.id ?? null;
}

function tell(key: string) {
  for (const listener of listeners.get(key) ?? []) {
    listener();
  }
}

function subscribe(key: string, listener: () => void): () => void {
  let set = listeners.get(key);
  if (!set) {
    set = new Set();
    listeners.set(key, set);
  }
  set.add(listener);
  return () => {
    set!.delete(listener);
  };
}

/**
 * The `refetchInterval` this user of list `key` gives its query: `ms` when it is the one that polls, else false.
 * `ms` false: this user doesn't want it polled now (quiet, a feed carries it).
 */
export function useSharedPoll(key: string, ms: number | false): number | false {
  const id = useId();
  useEffect(() => {
    if (ms === false) {
      return;
    }
    const list = wishes.get(key) ?? [];
    list.push({ id, ms });
    wishes.set(key, list);
    tell(key);
    return () => {
      const left = (wishes.get(key) ?? []).filter((w) => w.id !== id);
      if (left.length > 0) {
        wishes.set(key, left);
      } else {
        wishes.delete(key);
      }
      tell(key);
    };
  }, [key, ms, id]);
  const polling = useSyncExternalStore(
    (listener) => subscribe(key, listener),
    () => poller(key),
  );
  return ms !== false && polling === id ? ms : false;
}
