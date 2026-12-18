import React from "react";
import { Navigate, Outlet, Route, Routes, useLocation, useNavigate, useParams } from "react-router-dom";

import { CreateAppMessages } from "@/app/create.messages";
import { useReplayBrowserList, useReplayBrowserNavigation } from "@/lib/hooks/use_replay_browser_list";
import { useReplayPresenter, useReplays } from "@/lib/hooks/use_replays";
import { useSettings } from "@/lib/hooks/use_settings";
import { Tabs } from "@/pages/home/tabs/tabs";
import { FolderButtons } from "@/pages/replays/folder_buttons/folder_buttons";

import { AllHighlightsPage } from "./all_highlights/all_highlights_page";
import { usePlayFromReplayList } from "./replay_browser/play_from_list";
import { ReplayBrowser } from "./replay_browser/replay_browser";
import { ReplayBrowserMessages } from "./replay_browser/replay_browser.messages";
import { ReplayFileStats } from "./replay_file_stats/replay_file_stats";
import { ReplayGameFilter } from "./replay_game_chips";
import { ReplayGamesProvider } from "./replay_games";

export const ReplayBrowserPage = React.memo(() => {
  const presenter = useReplayPresenter();

  // Opening Replays refreshes it (like its Refresh button) so the last game is listed at once. Stays mounted
  // between the list and a replay's stats, so going back to the list keeps its place. Skipped while a load is
  // already running: the app's start-up one, or the one Profile's replays button starts before coming here.
  React.useEffect(() => {
    if (useReplays.getState().loading) {
      return;
    }
    const { rootSlpPath, extraSlpPaths } = useSettings.getState().settings;
    presenter.init(rootSlpPath, extraSlpPaths, true, useReplays.getState().currentFolder).catch(() => undefined);
  }, [presenter]);

  return (
    <ReplayGamesProvider>
      <Routes>
        <Route element={<ReplaysTabs />}>
          <Route path="list" element={<ReplayBrowser />} />
          <Route path="highlights" element={<AllHighlightsPage />} />
        </Route>
        <Route path=":filePath" element={<ChildPage />} />
        {/* (The header's Replays button always opens the Replays tab.) */}
        <Route path="*" element={<Navigate replace={true} to="list" />} />
      </Routes>
    </ReplayGamesProvider>
  );
});

const REPLAY_TABS = ["list", "highlights"] as const;

/** Replays | Highlights, as Home's tabs. */
const ReplaysTabs = () => {
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const current = REPLAY_TABS.find((tab) => pathname.endsWith(`/replays/${tab}`)) ?? "list";
  return (
    <div style={{ display: "flex", flexDirection: "column", flex: 1, minHeight: 0, minWidth: 0 }}>
      {/* The page's name over its tabs (docs/design/launcher-redesign.md §7). */}
      <div style={{ padding: "20px 28px 6px" }}>
        {/* The page's name, and the replay and video folders' buttons on its line (they were at a bar's foot). */}
        <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap", margin: "0 0 6px" }}>
          <h1 style={{ margin: "0 auto 0 0", fontSize: 28, whiteSpace: "nowrap" }}>{CreateAppMessages.replays()}</h1>
          <FolderButtons row={true} />
        </div>
        {/* (The first tab's underline from the page's edge, where the bar and the rows start: the tab list's
            own 10 px padding drawn back.) */}
        {/* The game filter on the tabs' line, at its right end (Spectate's icons); on its own line under the tabs only
            when the page is too narrow for both. */}
        <div
          style={{ display: "flex", alignItems: "center", flexWrap: "wrap", columnGap: 12, rowGap: 6, marginLeft: -10 }}
        >
          <div style={{ flex: "1 0 auto", minWidth: 0 }}>
            <Tabs
              value={current}
              onChange={(tab) => navigate(`/main/replays/${tab}`)}
              tabs={[
                { id: "list", label: ReplayBrowserMessages.replaysTab() },
                { id: "highlights", label: ReplayBrowserMessages.highlightsTab() },
              ]}
            />
          </div>
          <ReplayGameFilter />
        </div>
      </div>
      <Outlet />
    </div>
  );
};

const ChildPage = () => {
  const { filePath } = useParams<Record<string, any>>();
  const selectedFile = useReplays((store) => store.selectedFile);
  const decodedFilePath = decodeURIComponent(filePath);
  const nav = useReplayBrowserList();
  const { goToReplayList } = useReplayBrowserNavigation();

  const playFromList = usePlayFromReplayList();
  const onPlay = () => {
    void playFromList(decodedFilePath);
  };

  return (
    <ReplayFileStats
      filePath={decodedFilePath}
      file={selectedFile.fileResult}
      index={nav.index}
      total={nav.total}
      onNext={nav.selectNextFile}
      onPrev={nav.selectPrevFile}
      onClose={goToReplayList}
      onPlay={onPlay}
    />
  );
};
