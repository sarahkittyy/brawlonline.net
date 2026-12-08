// The launcher's Project+ release and the older ones kept for replays (docs/design/pplus-versions.md),
// for the replay rows' version tags, the stats page and Settings > Mod Versions.
import type { PPlusVersionInfo, PPlusVersionsInfo } from "@dolphin/types";
import { create } from "zustand";

type PPlusVersionsStore = {
  current: string | null;
  states: PPlusVersionInfo[];
  /** The player's own card's size. */
  currentCardBytes: number;
  /** Cards of other releases put aside next to the player's. */
  asideCards: NonNullable<PPlusVersionsInfo["asideCards"]>;
  loaded: boolean;
  setVersions: (
    current: string,
    states: PPlusVersionInfo[],
    more?: Omit<PPlusVersionsInfo, "current" | "states">,
  ) => void;
};

export const usePPlusVersions = create<PPlusVersionsStore>((set) => ({
  current: null,
  states: [],
  currentCardBytes: 0,
  asideCards: [],
  loaded: false,
  setVersions: (current, states, more) =>
    set({
      current,
      states,
      currentCardBytes: more?.currentCardBytes ?? 0,
      asideCards: more?.asideCards ?? [],
      loaded: true,
    }),
}));

let loading: Promise<void> | null = null;

/** Reads them again from main (after a download, a removal, or once at start). */
export function refreshPPlusVersions(): Promise<void> {
  if (!loading) {
    loading = window.electron.dolphin
      .getPPlusVersions()
      .then(({ current, states, ...more }) => usePPlusVersions.getState().setVersions(current, states, more))
      .catch(() => undefined)
      .finally(() => {
        loading = null;
      });
  }
  return loading;
}

/** The state of `release` when it is not the launcher's own (undefined: it is, or unknown). */
export function useOlderRelease(release: string | undefined | null): PPlusVersionInfo | "unknown" | undefined {
  const current = usePPlusVersions((s) => s.current);
  const state = usePPlusVersions((s) => s.states.find((x) => x.release === release));
  if (!release || !current || release === current) {
    return undefined;
  }
  return state ?? "unknown";
}
