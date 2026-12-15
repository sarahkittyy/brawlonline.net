/**
 * src/social/feeds.ts's answers for crates/social (tests/golden.rs): lists and changes made from a fixed seed, given
 * as JSON text (a key named `__proto__` is a key like any other in what the server sends), and the list after each,
 * with the changes from the list before to it that the launcher sends its page (diffFeed; null for none).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/social/tests/golden/feeds.golden.ts > src-tauri/crates/social/tests/golden/feeds.json
 */
import { applyFeedEvent, diffFeed, roomListOf } from "../../../../../src/social/feeds";

let seed = 4242;
const rand = (n: number) => {
  seed = (seed * 1103515245 + 12345) % 2 ** 31;
  return Math.floor(seed / 65536) % n;
};
const pick = <T>(list: readonly T[]): T => list[rand(list.length)];

const CODES = ["BBBB", "CCCC", "DDDD", "FFFF", "GGGG", "HHHH", "toString", "__proto__", "7"];
const item = (key: string) => {
  const k = rand(12) === 0 ? rand(9) : pick(CODES);
  return rand(15) === 0 ? pick<unknown>([null, 5, "text", []]) : { [key]: k, n: rand(100) };
};
const items = (key: string) => Array.from({ length: rand(6) }, () => item(key));
const keyOf = (field: string) => (field === "games" ? "id" : "code");
/** A change to a list with keys, as the server writes one (and now and then as it never would). */
const change = (key: string): unknown => {
  const d: Record<string, unknown> = {};
  if (rand(2) === 0) {
    d.remove = Array.from({ length: rand(3) }, () => (rand(8) === 0 ? rand(9) : pick(CODES)));
  }
  if (rand(2) === 0) {
    d.update = items(key);
  }
  if (rand(2) === 0) {
    d.insert = Array.from({ length: rand(3) }, () =>
      rand(10) === 0
        ? pick<unknown>([null, 5, {}])
        : { at: rand(8) === 0 ? pick<unknown>([-1, 1.5, "0", null]) : rand(7), item: item(key) },
    );
  }
  if (rand(3) === 0) {
    d.order = Array.from({ length: rand(6) }, () => pick(CODES));
  }
  if (rand(12) === 0) {
    d[pick(["remove", "update", "insert", "order"])] = pick<unknown>([null, 5, "text", {}]);
  }
  return d;
};
const FIELDS = [
  "rooms",
  "modRooms",
  "games",
  "friendRooms",
  "online",
  "updatedAt",
  "liveGames",
  "toString",
  "constructor",
  "__proto__",
  "gone",
];
const whole = (): string => {
  const parts: string[] = [];
  for (const field of FIELDS) {
    if (rand(3) === 0) {
      continue;
    }
    const value =
      field === "rooms" || field === "modRooms" || field === "games" || field === "friendRooms"
        ? rand(10) === 0
          ? pick<unknown>([null, 5, "text", {}])
          : items(keyOf(field))
        : pick<unknown>([rand(50), "x", null, [1, 2], { a: 1 }]);
    parts.push(`${JSON.stringify(field)}:${JSON.stringify(value)}`);
  }
  return `{${parts.join(",")}}`;
};
const patch = (): string => {
  const parts: string[] = [];
  for (const field of FIELDS) {
    if (rand(2) === 0) {
      continue;
    }
    const value =
      field === "rooms" || field === "modRooms" || field === "games"
        ? rand(8) === 0
          ? pick<unknown>([null, 5, "text", items(keyOf(field))])
          : change(keyOf(field))
        : pick<unknown>([rand(50), "x", null, [1, 2], { a: 1 }, items("code")]);
    parts.push(`${JSON.stringify(field)}:${JSON.stringify(value)}`);
  }
  if (rand(3) === 0) {
    parts.push(
      `"gone":${JSON.stringify(pick<unknown>([["online", "toString", "nothing"], "online", null, [5, null]]))}`,
    );
  }
  return `{${parts.join(",")}}`;
};

const cases: unknown[] = [];
// Each run: a whole list, then changes to what the one before gave.
for (let run = 0; run < 60; run++) {
  let copy: Record<string, unknown> | undefined =
    rand(6) === 0 ? undefined : (JSON.parse(whole()) as Record<string, unknown>);
  for (let step = 0; step < 6; step++) {
    const kind = rand(12);
    const ev =
      kind === 0
        ? `{"full":${whole()}}`
        : kind === 1
        ? pick([
            "null",
            "5",
            "{}",
            '{"full":5}',
            '{"patch":null}',
            '{"patch":[1]}',
            '{"full":[]}',
            '{"full":null,"patch":{"online":1}}',
          ])
        : kind === 2
        ? `{"full":${whole()},"patch":${patch()}}`
        : `{"patch":${patch()}}`;
    const before = copy === undefined ? null : JSON.stringify(copy);
    let after: string | null = null;
    let error: string | undefined;
    try {
      const next = applyFeedEvent(copy, JSON.parse(ev));
      after = next === undefined ? null : JSON.stringify(next);
      if (next !== undefined) {
        copy = next;
      }
      const diff =
        copy !== undefined && next !== undefined && before !== null ? diffFeed(JSON.parse(before), next) : undefined;
      cases.push({
        copy: before,
        ev,
        after,
        rooms: next === undefined ? null : JSON.stringify(roomListOf(next)),
        diff: diff === undefined ? null : JSON.stringify(diff),
      });
    } catch (err) {
      error = `${(err as Error).name}: ${(err as Error).message}`;
      cases.push({ copy: before, ev, error });
    }
  }
}
process.stdout.write(`${JSON.stringify({ cases }, null, 1)}\n`);
