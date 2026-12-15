/**
 * The lists the launcher used to poll, streamed on the social stream instead (docs/social-protocol.md §3.5): Home's
 * room list (`rooms`, what `GET /v1/rooms` answers) and Spectate's live games (`live`, `GET /v1/live?builds=1`). The
 * launcher asks for them (`POST /v1/social/feeds`) and gets the whole list (`full`), then only what changed (`patch`),
 * and the whole list again every minute. The server's side is accounts' `feeds.rs`; this applies its patches the same
 * way (its `apply`).
 */

import { sameValue } from "./state_changes";

type Obj = Record<string, unknown>;

/** The lists sent as changes by key: field -> the key field of its items. */
export const KEYED: Readonly<Record<string, string>> = { rooms: "code", modRooms: "code", games: "id" };

/** Fields only a server's `full` carries (its feeds.rs FULL_ONLY): left out of the changes sent to the page. */
const FULL_ONLY: ReadonlySet<string> = new Set(["updatedAt"]);

const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);

const keyOf = (item: unknown, key: string): string | undefined => {
  const k = isObj(item) ? item[key] : undefined;
  return typeof k === "string" ? k : undefined;
};

/**
 * Applies a keyed list's changes: `{all}` replaces it; otherwise drop `remove`, replace each `update` item in place by
 * its key, then put every item in `order`'s order when it comes (it lists them all), or else insert each `insert` item
 * at its index `at`, lowest first.
 */
export function applyKeyed(list: readonly unknown[], d: Obj, key: string): unknown[] {
  if (Array.isArray(d.all)) {
    return [...d.all];
  }
  const arr = (f: string): unknown[] => (Array.isArray(d[f]) ? (d[f] as unknown[]) : []);
  const remove = new Set(arr("remove").filter((k): k is string => typeof k === "string"));
  let out = list.filter((i) => {
    const k = keyOf(i, key);
    return k === undefined || !remove.has(k);
  });
  for (const u of arr("update")) {
    const k = keyOf(u, key);
    if (k === undefined) {
      continue;
    }
    const at = out.findIndex((i) => keyOf(i, key) === k);
    if (at >= 0) {
      out[at] = u;
    }
  }
  const inserts = arr("insert")
    .filter(isObj)
    .filter((e) => typeof e.at === "number" && Number.isInteger(e.at) && e.at >= 0 && "item" in e)
    .map((e) => ({ at: e.at as number, item: e.item }));
  if (Array.isArray(d.order)) {
    const byKey = new Map<string, unknown>();
    for (const i of [...out, ...inserts.map((e) => e.item)]) {
      const k = keyOf(i, key);
      if (k !== undefined) {
        byKey.set(k, i);
      }
    }
    out = [];
    for (const k of d.order) {
      const item = typeof k === "string" ? byKey.get(k) : undefined;
      if (item !== undefined) {
        out.push(item);
        byKey.delete(k as string);
      }
    }
    return out;
  }
  for (const { at, item } of [...inserts].sort((a, b) => a.at - b.at)) {
    out.splice(Math.min(at, out.length), 0, item);
  }
  return out;
}

/** Applies a patch to `base` (a new object): a field's new value, `null` for gone, a keyed list's changes. */
export function applyPatch(base: Obj, patch: Obj): Obj {
  const out: Obj = { ...base };
  for (const [k, v] of Object.entries(patch)) {
    const key = KEYED[k];
    if (v === null) {
      delete out[k];
    } else if (key && isObj(v)) {
      out[k] = applyKeyed(Array.isArray(out[k]) ? (out[k] as unknown[]) : [], v, key);
    } else {
      out[k] = v;
    }
  }
  return out;
}

/** A feed event's list: `full` replaces the copy, `patch` changes it; `undefined` for anything else. */
export function applyFeedEvent(copy: Obj | undefined, ev: unknown): Obj | undefined {
  if (!isObj(ev)) {
    return undefined;
  }
  if (isObj(ev.full)) {
    return { ...ev.full };
  }
  if (isObj(ev.patch) && copy) {
    return applyPatch(copy, ev.patch);
  }
  return undefined;
}

/**
 * What turns list `old` into `next`, items told apart by their `key` field, as the server's diff_keyed makes it;
 * `undefined` when they are the same. Items without the key, or with one used twice, can't be told apart: `{all}`.
 */
export function diffKeyed(old: readonly unknown[], next: readonly unknown[], key: string): Obj | undefined {
  if (sameValue(old, next)) {
    return undefined;
  }
  const keys = (list: readonly unknown[]): string[] | undefined => {
    const ks = list.map((i) => keyOf(i, key));
    return ks.every((k): k is string => k !== undefined) && new Set(ks).size === ks.length ? ks : undefined;
  };
  const oldKeys = keys(old);
  const nextKeys = keys(next);
  if (!oldKeys || !nextKeys) {
    return { all: [...next] };
  }
  const oldAt = new Map(oldKeys.map((k, i) => [k, i]));
  const nextSet = new Set(nextKeys);
  const remove = oldKeys.filter((k) => !nextSet.has(k));
  const update: unknown[] = [];
  const insert: { at: number; item: unknown }[] = [];
  const kept: number[] = [];
  nextKeys.forEach((k, i) => {
    const j = oldAt.get(k);
    if (j === undefined) {
      insert.push({ at: i, item: next[i] });
    } else {
      kept.push(j);
      if (!sameValue(old[j], next[i])) {
        update.push(next[i]);
      }
    }
  });
  const out: Obj = {};
  if (remove.length > 0) {
    out.remove = remove;
  }
  if (update.length > 0) {
    out.update = update;
  }
  if (insert.length > 0) {
    out.insert = insert;
  }
  // The kept items' old places, in their new order: rising unless they moved among themselves.
  if (kept.some((k, n) => n > 0 && kept[n - 1] > k)) {
    out.order = nextKeys;
  }
  return out;
}

/**
 * The patch from list `old` to list `next` that applyPatch applies, as the server's diff makes it (each top-level field
 * that changed, `null` when gone, a keyed list's changes); `undefined` when nothing but FULL_ONLY's fields changed. The
 * launcher sends its page these instead of the whole list (about 120 KB at 500 online), and nothing when unchanged.
 */
export function diffFeed(old: Obj, next: Obj): Obj | undefined {
  const has = (o: Obj, k: string) => Object.prototype.hasOwnProperty.call(o, k);
  const out: Obj = {};
  // A field named `__proto__` is the list's own, as JSON.parse makes it (an assignment would set the prototype).
  const put = (k: string, v: unknown) =>
    Object.defineProperty(out, k, { value: v, enumerable: true, writable: true, configurable: true });
  for (const [k, v] of Object.entries(next)) {
    const before = has(old, k) ? old[k] : undefined;
    if (FULL_ONLY.has(k) || (has(old, k) && sameValue(before, v))) {
      continue;
    }
    const key = has(KEYED, k) ? KEYED[k] : undefined;
    if (key && Array.isArray(v)) {
      const d = Array.isArray(before) ? diffKeyed(before, v, key) : { all: [...v] };
      if (d) {
        put(k, d);
      }
    } else {
      put(k, v);
    }
  }
  for (const k of Object.keys(old)) {
    if (!has(next, k) && !FULL_ONLY.has(k)) {
      put(k, null);
    }
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

/**
 * The room list as `GET /v1/rooms` answers it, from the feed's copy: the friends-only rooms the player may see go
 * first, as the server puts them.
 */
export function roomListOf(copy: Obj): Obj {
  const { friendRooms, ...rest } = copy;
  const rooms = Array.isArray(rest.rooms) ? rest.rooms : [];
  return { ...rest, rooms: [...(Array.isArray(friendRooms) ? friendRooms : []), ...rooms] };
}
