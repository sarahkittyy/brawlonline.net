import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { create } from "zustand";

import { HighlightList } from "./highlight_list";

const services = vi.hoisted(() => ({
  dolphinService: { onEvent: () => () => undefined },
  replayService: { getHighlights: vi.fn() },
}));
vi.mock("@/services", () => ({ useServices: () => services }));
vi.mock("@/lib/hooks/use_settings", () => {
  type Settings = Record<string, unknown>;
  const useSettingsStore = create<{
    settings: Settings;
    applyUpdates: (u: { key: string; value: unknown }[]) => void;
  }>((set) => ({
    settings: {
      favoriteHighlights: [],
      manualClips: [],
      removedHotkeyClips: [],
    },
    applyUpdates: (updates) =>
      set((s) => ({
        settings: {
          ...s.settings,
          ...Object.fromEntries(updates.map((u) => [u.key, u.value])),
        },
      })),
  }));
  return {
    useSettingsStore,
    useSetting: (key: string) => [useSettingsStore((s) => s.settings[key])],
  };
});
vi.mock("@/lib/dolphin/use_dolphin_actions", () => ({
  useDolphinActions: () => ({}),
}));
vi.mock("@/pages/replays/replay_games", () => ({
  RecordingStockIcon: () => null,
  useRecordingCharacterIcon: () => () => undefined,
}));
vi.mock("./highlight_playlist", () => ({
  useHighlightPlayer: () => async () => undefined,
}));
vi.mock("./render_jobs", () => ({
  RenderJobs: () => null,
  useRenderJobs: () => [],
}));
vi.mock("./replay_version_note", () => ({ ReplayVersionNote: () => null }));
vi.mock("./windowed_rows", () => ({
  useWindowedRows: (keys: string[]) => ({
    start: 0,
    end: keys.length,
    before: 0,
    after: 0,
    measure: () => () => undefined,
    scrollToRow: () => undefined,
  }),
}));

afterEach(cleanup);

it("a hotkey clip has the manual clips' remove button, and stays away once removed (bug report #1243)", async () => {
  const updateSettings = vi.fn(async () => undefined);
  (window as unknown as { launcher: unknown }).launcher = {
    settings: { updateSettings },
  };
  const clip = (startFrame: number, endFrame: number) => ({
    kind: "clip",
    port: 1,
    frame: endFrame,
    startFrame,
    endFrame,
  });
  services.replayService.getHighlights.mockResolvedValue({
    players: [],
    highlights: [],
    // Both in the game's first 20 seconds: they start at the same frame.
    clips: [clip(0, 600), clip(0, 1080)],
  });
  const list = () =>
    render(
      <QueryClientProvider client={new QueryClient()}>
        <HighlightList filePath="a|b.brep" />
      </QueryClientProvider>,
    );
  const page = list();
  const buttons = await page.findAllByLabelText("Remove this clip");
  expect(buttons).toHaveLength(2);
  fireEvent.click(buttons[0]);
  expect(updateSettings).toHaveBeenCalledWith([{ key: "removedHotkeyClips", value: ["a|b.brep|0|600"] }]);
  expect(page.getAllByLabelText("Remove this clip")).toHaveLength(1);

  // The replay still has the press: opened again, the clip is found again and left out.
  page.unmount();
  expect(await list().findAllByLabelText("Remove this clip")).toHaveLength(1);
});
