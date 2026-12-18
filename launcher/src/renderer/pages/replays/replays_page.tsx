import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import React from "react";
import { Navigate, Route, Routes, useNavigate, useParams } from "react-router-dom";

import { useReplayBrowserList, useReplayBrowserNavigation } from "@/lib/hooks/use_replay_browser_list";
import { useReplays } from "@/lib/hooks/use_replays";
import { MatchHistoryPage } from "@/pages/match_history/match_history_page";
import { FolderButtons } from "@/pages/replays/folder_buttons/folder_buttons";
import { useReplayListPlayer } from "@/pages/replays/replay_file_stats/highlights/highlight_playlist";

import { AllHighlightsPage } from "./all_highlights/all_highlights_page";
import { ReplayBrowserMessages } from "./replay_browser/replay_browser.messages";
import { GameProfileHeaderMessages } from "./replay_file_stats/game_profile_header/game_profile_header.messages";
import { ReplayFileStats } from "./replay_file_stats/replay_file_stats";
import { ReplayGameFilter } from "./replay_game_chips";
import { ReplayGamesProvider } from "./replay_games";

/**
 * Matches & Replays (docs/design/match-history-and-replays.md): the sets and their games (`list`), every replay's
 * highlights (`highlights`, opened from the list's title line), and a replay's stats page.
 */
export const ReplayBrowserPage = React.memo(() => {
  return (
    <ReplayGamesProvider>
      <Routes>
        <Route path="list" element={<MatchHistoryPage />} />
        <Route path="highlights" element={<HighlightsView />} />
        <Route path=":filePath" element={<ChildPage />} />
        {/* (The sidebar's entry always opens the list.) */}
        <Route path="*" element={<Navigate replace={true} to="list" />} />
      </Routes>
    </ReplayGamesProvider>
  );
});

/** Every replay's highlights under their name, the back arrow to the list on its left, the game filter on the right. */
const HighlightsView = () => {
  const navigate = useNavigate();
  return (
    <div style={{ display: "flex", flexDirection: "column", flex: 1, minHeight: 0, minWidth: 0 }}>
      <div style={{ padding: "20px 28px 6px" }}>
        <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap", margin: "0 0 6px" }}>
          <Tooltip title={GameProfileHeaderMessages.backToReplays()}>
            <IconButton onClick={() => navigate("/main/replays/list")} style={{ marginLeft: -8 }}>
              <ArrowBackIcon />
            </IconButton>
          </Tooltip>
          <h1 style={{ margin: "0 auto 0 0", fontSize: 28, whiteSpace: "nowrap" }}>
            {ReplayBrowserMessages.highlightsTab()}
          </h1>
          <ReplayGameFilter />
          <FolderButtons row={true} />
        </div>
      </div>
      <AllHighlightsPage />
    </div>
  );
};

const ChildPage = () => {
  const { filePath } = useParams<Record<string, any>>();
  const selectedFile = useReplays((store) => store.selectedFile);
  const decodedFilePath = decodeURIComponent(filePath);
  const nav = useReplayBrowserList();
  const { goToReplayList } = useReplayBrowserNavigation();

  // Play: the set the page was opened from as the playback's << >> (its games are the list's files then).
  const playInList = useReplayListPlayer();
  const onPlay = () => {
    const paths = useReplays.getState().files.map((f) => f.fullPath);
    void playInList(paths.includes(decodedFilePath) ? paths : [decodedFilePath], decodedFilePath);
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
