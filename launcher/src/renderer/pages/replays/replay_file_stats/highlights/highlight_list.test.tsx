import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { HighlightEntry } from "./highlight_list";
import { HighlightRows } from "./highlight_list";
import { usePlaylistStore } from "./highlight_nav";

const scrolledTo = vi.hoisted(() => [] as number[]);
const services = vi.hoisted(() => ({ dolphinService: { onEvent: () => () => undefined } }));
vi.mock("@/services", () => ({ useServices: () => services }));
vi.mock("@/lib/hooks/use_settings", () => ({ useSetting: () => [undefined], useSettings: () => undefined }));
vi.mock("@/lib/dolphin/use_dolphin_actions", () => ({ useDolphinActions: () => ({}) }));
vi.mock("./favorites", () => ({
  favoriteKey: () => "",
  useFavoriteHighlights: () => ({ favorites: new Set(), toggle: () => undefined }),
}));
vi.mock("./manual_clips", () => ({ useManualClips: () => ({ clips: [], remove: () => undefined }) }));
vi.mock("./render_jobs", () => ({ RenderJobs: () => null, useRenderJobs: () => [] }));
// No row is drawn (start = end): only which one is brought into view. `scrollToRow` is another function each time, as
// it is whenever a row that came into view was measured.
vi.mock("./windowed_rows", () => ({
  useWindowedRows: () => ({
    start: 0,
    end: 0,
    before: 0,
    after: 0,
    measure: () => () => undefined,
    scrollToRow: (index: number) => scrolledTo.push(index),
  }),
}));

const entry = (n: number): HighlightEntry => ({
  key: `row ${n}`,
  path: `${n}.brep`,
  game: { players: [], highlights: [], clips: [] } as unknown as HighlightEntry["game"],
  row: { kind: "clip", port: 1, frame: n, startFrame: n, endFrame: n + 100 },
});
const list = (entries: HighlightEntry[]) => (
  <HighlightRows sourceId="highlights" entries={entries} resetKey="all" comboName={() => ""} />
);
const plays = (n: number | null) =>
  act(() =>
    usePlaylistStore.setState(
      n === null
        ? { current: null, commandId: null }
        : {
            source: "highlights",
            commandId: `play ${n}`,
            current: { key: `row ${n}`, path: `${n}.brep`, startFrame: n, endFrame: n + 100 },
          },
    ),
  );

beforeEach(() => {
  scrolledTo.length = 0;
});
afterEach(() => {
  cleanup();
  plays(null);
});

it("brings the row playing into view once, and leaves the scroll to the player then (bug report #1209)", () => {
  const entries = [entry(1), entry(2), entry(3)];
  const page = render(list(entries));
  expect(scrolledTo).toEqual([]);
  plays(2);
  expect(scrolledTo).toEqual([1]);
  // Rows measured as they come into view, or more of them found above it: the player is scrolling.
  page.rerender(list(entries));
  page.rerender(list([entry(0), ...entries]));
  expect(scrolledTo).toEqual([1]);
  // Dolphin's next button.
  plays(3);
  expect(scrolledTo).toEqual([1, 3]);
});
