import type { DateFilter } from "@database/filters/types";
import type { FileResult } from "@replays/types";
import { useCallback, useEffect, useRef } from "react";
import { useNavigate } from "react-router-dom";
import { create } from "zustand";

import { useSettings } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { ReplayBrowserMessages } from "@/pages/replays/replay_browser/replay_browser.messages";
import { useServices } from "@/services";

import { fileNameOf } from "./favorite_replays";
import type { ListMode } from "./list_mode_select";
import { isSpectatedFile } from "./match_sets";
import type { TaggedPlayer } from "./player_filter";

/** A game the list was opened at (a highlight's Show in Replays): the list is its day's until another is picked. */
export type Jump = {
  /** Another one each time, for the list's scroll. */
  id: number;
  path: string;
  /** When the game started (milliseconds), and the day of it. */
  time: number;
  day: DateFilter;
  /** Its set is still looked for; found: opened, its row coming into view and outlined; seen: that is over. */
  state: "looking" | "found" | "seen";
};

/**
 * The list as the player left it, for the launcher's run: its filters and opened sets (and its scroll, the list's
 * persistScrollId), so back from a game's stats page they are where they were, not the list's top.
 */
export const useListView = create<{
  players: TaggedPlayer[];
  /** The fighter picked (Project+'s kind): the sets someone played it in. */
  character: number | null;
  mode: ListMode;
  open: ReadonlySet<string>;
  jump: Jump | null;
}>(() => ({
  players: [],
  character: null,
  mode: "all",
  open: new Set(),
  jump: null,
}));

// (A filter picked is of the whole list again, not of the day jumped to.)
export const setPlayers = (players: TaggedPlayer[]) => useListView.setState({ players, jump: null });
export const setCharacter = (character: number | null) => useListView.setState({ character, jump: null });
export const setMode = (mode: ListMode) => useListView.setState({ mode, jump: null });
export const leaveJump = () => useListView.setState({ jump: null });

/** The day (on this computer's clock) a time is in, as the filter of its games. */
export function dayOf(time: number): DateFilter {
  const start = new Date(time);
  start.setHours(0, 0, 0, 0);
  const end = new Date(start);
  end.setDate(end.getDate() + 1);
  return { type: "date", minDate: start.toISOString(), maxDateExclusive: end.toISOString() };
}

let jumps = 0;

/** Opens the list at a game: its day's sets with no other filter, its own opened. False: when it was played isn't known. */
export function jumpTo(file: FileResult): boolean {
  const time = Date.parse(file.game.startTime ?? "");
  if (!Number.isFinite(time)) {
    return false;
  }
  useListView.setState({
    players: [],
    character: null,
    mode: isSpectatedFile(file.fileName) ? "spectated" : "all",
    jump: { id: ++jumps, path: file.fullPath, time, day: dayOf(time), state: "looking" },
  });
  return true;
}

/** Shows a replay (by its path) in the Replays list. */
export const useShowInReplays = () => {
  const { replayService } = useServices();
  const { showError } = useToasts();
  const navigate = useNavigate();
  return useCallback(
    async (path: string) => {
      try {
        // (The folders indexed first, as the list does. Another folder's file can have the same name.)
        const { rootSlpPath, extraSlpPaths } = useSettings.getState().settings;
        await replayService.findReplaysForMatches([], [rootSlpPath, ...extraSlpPaths].filter(Boolean));
        const named = await replayService.listGames([{ type: "fileName", fileNames: [fileNameOf(path)] }], 2000);
        const file = named.find((g) => g.fullPath === path);
        if (file && jumpTo(file)) {
          navigate("/main/replays/list");
        } else {
          showError(ReplayBrowserMessages.noSlpFilesFound());
        }
      } catch (err) {
        showError(err);
      }
    },
    [replayService, showError, navigate],
  );
};

/** How long the row jumped to is outlined (its CSS animation's length). */
const OUTLINED_MS = 3000;

/** A game's row: brought into view and outlined for a moment when it is the one jumped to. */
export const useJumpedTo = (path: string) => {
  const ref = useRef<HTMLDivElement>(null);
  const jumpedTo = useListView((s) => s.jump?.state === "found" && s.jump.path === path);
  useEffect(() => {
    if (!jumpedTo) {
      return;
    }
    ref.current?.scrollIntoView({ block: "center" });
    const timer = setTimeout(
      () => useListView.setState((s) => ({ jump: s.jump && { ...s.jump, state: "seen" } })),
      OUTLINED_MS,
    );
    return () => clearTimeout(timer);
  }, [jumpedTo]);
  return { ref, jumpedTo };
};
