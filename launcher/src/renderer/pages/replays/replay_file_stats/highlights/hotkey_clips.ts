/**
 * Hotkey clips taken out of the lists (docs/design/highlights.md §9). They are found in the replay, where the presses stay,
 * so the settings keep which ones are not to be shown (`removedHotkeyClips`): by replay path, start and end frame
 * (two clips of a game's first 20 seconds start at the same frame).
 */
import type { ReplayClip } from "@replays/highlights/types";
import { useCallback, useMemo } from "react";

import { useSetting, useSettingsStore } from "@/lib/hooks/use_settings";

import type { HighlightEntry } from "./highlight_list";

const hotkeyClipKey = (path: string, clip: Pick<ReplayClip, "startFrame" | "endFrame">) =>
  `${path}|${clip.startFrame}|${clip.endFrame}`;

export const useHotkeyClips = () => {
  const [removed] = useSetting("removedHotkeyClips");
  const set = useMemo(() => new Set(removed), [removed]);

  const isRemoved = useCallback((path: string, clip: ReplayClip) => set.has(hotkeyClipKey(path, clip)), [set]);

  const remove = useCallback((entry: HighlightEntry) => {
    const key = hotkeyClipKey(entry.path, entry.row);
    // (From the store, put there at once, as favorites.ts does.)
    const now = useSettingsStore.getState().settings.removedHotkeyClips;
    const next = now.includes(key) ? now : [...now, key];
    useSettingsStore.getState().applyUpdates([{ key: "removedHotkeyClips", value: next }]);
    void window.launcher.settings.updateSettings([{ key: "removedHotkeyClips", value: next }]);
  }, []);

  return { isRemoved, remove };
};
