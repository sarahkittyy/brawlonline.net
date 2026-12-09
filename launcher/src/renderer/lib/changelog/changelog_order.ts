// The order the popup shows the feed in. The server's is by date, newest first; Push both publishes
// the launcher's patch notes before its push and EmissaryRecomp's only once that release is out (an
// hour or so later), so the recomp's came out on top of the launcher's they shipped with. Shown, the
// launcher's go first: an EmissaryRecomp entry published within PAIR_MS after a launcher one goes just
// below it. One further off (a recomp release of its own) keeps its place by date. Only the display
// changes: what is new (changelog_dialog.tsx) still goes by the server's order.
import type { ChangelogEntry } from "./changelog_feed";

/** How long after the launcher's patch notes EmissaryRecomp's still count as the same push's. */
export const PAIR_MS = 24 * 60 * 60 * 1000;

type Ordered = Pick<ChangelogEntry, "publishedAt"> & Partial<Pick<ChangelogEntry, "emissaryVersion">>;

/** `entries` newest first, as the server sends them: the launcher's above EmissaryRecomp's of the same push. */
export function launcherNotesFirst<T extends Ordered>(entries: readonly T[]): T[] {
  const out: T[] = [];
  // EmissaryRecomp's since the last launcher one, newest first.
  let above: T[] = [];
  for (const e of entries) {
    if (e.emissaryVersion != null) {
      above.push(e);
      continue;
    }
    const at = Date.parse(e.publishedAt);
    const near = (x: T) => {
      const after = Date.parse(x.publishedAt) - at;
      return after >= 0 && after <= PAIR_MS;
    };
    out.push(...above.filter((x) => !near(x)), e, ...above.filter(near));
    above = [];
  }
  out.push(...above);
  return out;
}
