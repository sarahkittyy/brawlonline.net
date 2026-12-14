/**
 * How this crate's golden files are written: an object of lists, one case per line (small files,
 * readable diffs).
 */
export function printGolden(groups: Record<string, unknown[]>): void {
  const parts = Object.entries(groups).map(
    ([name, cases]) => `${JSON.stringify(name)}: [\n${cases.map((c) => JSON.stringify(c)).join(",\n")}\n]`,
  );
  // eslint-disable-next-line no-console
  console.log(`{\n${parts.join(",\n")}\n}`);
}

/** A fixed-seed random number generator (mulberry32), 0 <= n < 1. */
export function seededRandom(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** What a call gives: `{ ok: value }` or `{ error: message, name }`. */
export function outcome<T>(call: () => T): { ok: T } | { error: string; name: string } {
  try {
    return { ok: call() };
  } catch (err) {
    return { error: (err as Error).message, name: (err as Error).name };
  }
}
