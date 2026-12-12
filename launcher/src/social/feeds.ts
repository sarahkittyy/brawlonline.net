/**
 * The lists the launcher used to poll, streamed on the social stream instead (docs/social-protocol.md §3.5): Home's
 * room list (`rooms`, what `GET /v1/rooms` answers) and Spectate's live games (`live`, `GET /v1/live?builds=1`). The
 * launcher asks for them (`POST /v1/social/feeds`) and gets the whole list (`full`), then only what changed (`patch`),
 * and the whole list again every minute. The server's side is accounts' `feeds.rs`; this applies its patches the same
 * way (its `apply`).
 */

type Obj = Record<string, unknown>;

/** The lists sent as changes by key: field -> the key field of its items. */
export const KEYED: Readonly<Record<string, string>> = { rooms: "code", modRooms: "code", games: "id" };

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
 * The room list as `GET /v1/rooms` answers it, from the feed's copy: the friends-only rooms the player may see go
 * first, as the server puts them.
 */
export function roomListOf(copy: Obj): Obj {
  const { friendRooms, ...rest } = copy;
  const rooms = Array.isArray(rest.rooms) ? rest.rooms : [];
  return { ...rest, rooms: [...(Array.isArray(friendRooms) ? friendRooms : []), ...rooms] };
}
