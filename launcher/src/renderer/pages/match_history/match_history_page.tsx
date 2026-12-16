import { buildName } from "@common/online_games";
import Button from "@mui/material/Button";
import Table from "@mui/material/Table";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import Tooltip from "@mui/material/Tooltip";
import Typography from "@mui/material/Typography";
import type { GameEnding, MatchReplay } from "@replays/types";
import type { UseQueryResult } from "@tanstack/react-query";
import { useQueries } from "@tanstack/react-query";
import React, { useCallback, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import { InfiniteScrollContainer } from "@/components/infinite_scroll_container/infinite_scroll_container";
import { PagedListStatus } from "@/components/paged_list_status/paged_list_status";
import { UserName } from "@/components/user_name/user_name";
import { useCursorPages } from "@/lib/hooks/use_cursor_pages";
import { useReplayFilter } from "@/lib/hooks/use_replay_filter";
import { useReplayHighlight } from "@/lib/hooks/use_replay_highlight";
import { useReplayPresenter } from "@/lib/hooks/use_replays";
import { useSettings } from "@/lib/hooks/use_settings";
import {
  formatMatchScore,
  formatPlace,
  formatRating,
  formatRatingChange,
  HIDDEN_RATING,
  matchNote,
  matchSides,
  modeLabel,
  playerName,
  ratingChangeColor,
  TEAM_COLORS,
  teamName,
} from "@/lib/ranked_format";
import { monthDayHourFormat } from "@/lib/time";
import { RulesetsPageMessages } from "@/pages/rulesets/rulesets_page.messages";
import { useServices } from "@/services";
import type { AuthUser } from "@/services/auth/types";
import type { MatchHistoryFilter, MatchHistoryItem, MatchHistoryPlayer, MatchOpponent } from "@/services/backend/types";

import { MatchHistoryPageMessages as Messages } from "./match_history_page.messages";
import { PlayerFilter } from "./player_filter";
import { type MatchHistoryRow, condenseRoomRuns } from "./room_runs";

/**
 * Match history (docs/design/launcher-redesign.md §10), the sidebar's page above Replays: the logged-in player's matches
 * (docs/design/replays.md §9.2 for the replays column), filtered by mode and by the players they played with.
 */
export const MatchHistoryPage = React.memo(function MatchHistoryPage({ user }: { user: AuthUser }) {
  return (
    <div style={{ display: "flex", flexDirection: "column", flex: 1, minWidth: 0, padding: "20px 28px 0" }}>
      <h1 style={{ margin: "0 0 12px", fontSize: 28, whiteSpace: "nowrap" }}>{Messages.matchHistory()}</h1>
      <MatchHistory uid={user.uid} compact={true} />
    </div>
  );
});

/**
 * The player's match history: the mode buttons, and the player filter on their left (the matches every tagged player
 * played in).
 */
export const MatchHistory = ({
  uid,
  compact = false,
}: {
  uid: string;
  /** Four columns (beside the sidebar and the players rail): the date under the mode, the player's own rating change
   * under the score. */
  compact?: boolean;
}) => {
  const [players, setPlayers] = useState<MatchOpponent[]>([]);
  const opponent = players.map((p) => p.uid).join(",");
  const { backendService } = useServices();
  const [mode, setMode] = useState<MatchHistoryFilter>("all");
  const fetchPage = useCallback(
    async (before: string | undefined) => {
      const page = await backendService.fetchMatchHistory(mode, before, opponent ? { opponent } : undefined);
      return { items: page.matches, next: page.next };
    },
    [backendService, mode, opponent],
  );
  // Fresh on every visit and when the window regains focus (a set settles while the player is in
  // Dolphin), like the rating above; else a set shows "In progress" until the launcher restarts.
  const pages = useCursorPages<MatchHistoryItem>({
    queryKey: ["matchHistory", uid, mode, opponent],
    fetchPage,
    refresh: true,
  });
  const replays = useMatchReplays(pages.items);
  // A room's games in a row with the same players are one row (bug report #387); a run cut by a page joins up as the
  // next page loads.
  const rows = useMemo(() => condenseRoomRuns(pages.items), [pages.items]);
  const rowReplays = useMemo(() => {
    const data = replays.data;
    const byRow = new Map<string, MatchReplay[] | null>();
    for (const r of rows) {
      byRow.set(
        r.matchId,
        !data ? null : r.matchIds.length === 1 ? data[r.matchId] ?? null : r.matchIds.flatMap((id) => data[id] ?? []),
      );
    }
    return byRow;
  }, [rows, replays.data]);

  return (
    <>
      <div style={{ display: "flex", alignItems: "center", gap: 12, marginBottom: 8, flexWrap: "wrap" }}>
        <PlayerFilter value={players} onChange={setPlayers} />
        <span style={{ flex: 1 }} />
        <ToggleButtonGroup
          size="small"
          exclusive={true}
          sx={{ "& .MuiToggleButton-root": { textTransform: "none", py: "3px", px: "10px", lineHeight: 1.4 } }}
          value={mode}
          onChange={(_, value: MatchHistoryFilter | null) => value && setMode(value)}
        >
          <ToggleButton value="all">{Messages.all()}</ToggleButton>
          <ToggleButton value="ranked">{Messages.ranked()}</ToggleButton>
          <ToggleButton value="unranked">{Messages.unranked()}</ToggleButton>
          <ToggleButton value="rooms">{Messages.rooms()}</ToggleButton>
          <ToggleButton value="twos">{Messages.twos()}</ToggleButton>
        </ToggleButtonGroup>
      </div>
      <div style={{ flex: 1, minHeight: 0 }}>
        <InfiniteScrollContainer
          onLoadMore={pages.loadMore}
          hasMore={pages.hasMore && !pages.error}
          isLoading={pages.isLoading || pages.isLoadingMore}
          resetKey={`${mode}:${opponent}`}
        >
          {pages.items.length > 0 && (
            <Table size="small" stickyHeader={true}>
              <TableHead>
                <TableRow>
                  <TableCell>{Messages.mode()}</TableCell>
                  {!compact && <TableCell>{Messages.date()}</TableCell>}
                  {!compact && <TableCell>{Messages.you()}</TableCell>}
                  <TableCell align="center">{Messages.score()}</TableCell>
                  <TableCell>{Messages.opponent()}</TableCell>
                  <TableCell>{Messages.replays()}</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {rows.map((m) => (
                  <MatchRow
                    key={m.matchId}
                    item={m}
                    myUid={uid}
                    replays={rowReplays.get(m.matchId) ?? null}
                    compact={compact}
                  />
                ))}
              </TableBody>
            </Table>
          )}
          {!pages.isLoading && !pages.error && pages.items.length === 0 && (
            <Typography variant="body2" color="text.secondary" sx={{ padding: 2 }}>
              {Messages.noMatches()}
            </Typography>
          )}
          <PagedListStatus pages={pages} />
        </InfiniteScrollContainer>
      </div>
    </>
  );
};

/** The matches whose replays are looked up together: a page of the list (MATCH_HISTORY_PAGE_SIZE). */
const MATCH_REPLAYS_GROUP = 20;

/** The groups' lookups as one: every match found so far (`undefined` until a group has answered). */
const combineMatchReplays = (results: UseQueryResult<Record<string, MatchReplay[]>>[]) => {
  const found = results.filter((r) => r.data != null);
  return { data: found.length > 0 ? Object.assign({}, ...found.map((r) => r.data)) : undefined } as {
    data: Record<string, MatchReplay[]> | undefined;
  };
};

/**
 * The replays on this computer of each listed match (docs/design/replays.md §9.2): every player's
 * Dolphin saves the games it played, named by match in the file, so the server's match id finds
 * them in the replay folders. Looked up a page of matches at a time, so a page loaded further down
 * looks up its own matches alone; the newest page again when the window regains focus (a set just
 * played), not every page loaded (board card, 2026-12-15); all again when the folders change.
 */
const useMatchReplays = (items: MatchHistoryItem[]) => {
  const { replayService } = useServices();
  const rootSlpPath = useSettings((store) => store.settings.rootSlpPath);
  const extraSlpPaths = useSettings((store) => store.settings.extraSlpPaths);
  const groups = useMemo(() => {
    const ids = items.map((m) => m.matchId);
    const out: string[][] = [];
    for (let at = 0; at < ids.length; at += MATCH_REPLAYS_GROUP) {
      out.push(ids.slice(at, at + MATCH_REPLAYS_GROUP));
    }
    return out;
  }, [items]);
  return useQueries({
    queries: groups.map((matchIds, i) => ({
      queryKey: ["matchReplays", matchIds, rootSlpPath, extraSlpPaths],
      queryFn: () => replayService.findReplaysForMatches(matchIds, [rootSlpPath, ...extraSlpPaths]),
      refetchOnWindowFocus: i === 0 ? ("always" as const) : false,
    })),
    combine: combineMatchReplays,
  });
};

const dirname = (p: string) => p.slice(0, Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\")));

/** The replay folder (Settings > Replays: the root or an extra one) that holds `file`, else its own folder. */
const replayRootOf = (file: string, roots: string[]): string => {
  const holding = roots.filter((r) => r && window.launcher.utils.isSubdirectory(r, file));
  return holding.sort((a, b) => b.length - a.length)[0] ?? dirname(file);
};

/** A match's replays: the button opens Replays, refreshed, with them pulsing gold (a set's games are one file each). */
const ReplaysCell = ({ replays }: { replays: MatchReplay[] | null }) => {
  if (!replays || replays.length === 0) {
    return (
      <Tooltip title={Messages.noReplaysHint()}>
        <span style={{ fontSize: 12, color: "var(--text-secondary)" }}>{Messages.noReplays()}</span>
      </Tooltip>
    );
  }
  return <ShowReplaysButton replays={replays.map((r) => r.path)} />;
};

/** Under the score: the games on this computer that added no win, so 0 - 2 beside 3 replays adds up. */
const NoWinGamesNote = ({ replays }: { replays: MatchReplay[] | null }) => {
  const count = (ending: GameEnding) => replays?.filter((r) => r.ending === ending).length ?? 0;
  const text = Messages.noWinGames({
    draw: count("draw"),
    quit: count("quit"),
    desync: count("desync"),
    unfinished: count("unfinished"),
  });
  if (!text) {
    return null;
  }
  return (
    <Tooltip title={Messages.noWinGamesHint()}>
      <div style={{ fontSize: 12, fontWeight: "normal", whiteSpace: "normal", color: "var(--text-secondary)" }}>
        {text}
      </div>
    </Tooltip>
  );
};

const ShowReplaysButton = ({ replays }: { replays: string[] }) => {
  const presenter = useReplayPresenter();
  const navigate = useNavigate();
  const setSearchText = useReplayFilter((store) => store.setSearchText);
  const highlight = useReplayHighlight((store) => store.highlight);
  const rootSlpPath = useSettings((store) => store.settings.rootSlpPath);
  const extraSlpPaths = useSettings((store) => store.settings.extraSlpPaths);
  const show = () => {
    // All replays (the replay folder with its month folders), newest first, no search hiding them
    setSearchText("");
    highlight(replays);
    void presenter.loadFolder(replayRootOf(replays[0], [rootSlpPath, ...extraSlpPaths]), true).catch(() => undefined);
    navigate("/main/replays/list");
  };
  return (
    <Tooltip title={Messages.showHint(replays.length)}>
      <Button size="small" variant="outlined" onClick={show} style={{ whiteSpace: "nowrap" }}>
        {Messages.show(replays.length)}
      </Button>
    </Tooltip>
  );
};

export const MatchRow = React.memo(function MatchRow({
  item,
  myUid,
  replays = null,
  compact = false,
}: {
  /** A match, or a room's games in a row with the same players (`matchIds`, room_runs.ts). */
  item: MatchHistoryItem & Partial<Pick<MatchHistoryRow, "matchIds">>;
  myUid: string;
  replays?: MatchReplay[] | null;
  compact?: boolean;
}) {
  // A room's team battle: my teammates on my side. A free-for-all: everyone else's place.
  const [mine, others] = matchSides(item, myUid);
  // A room run's free-for-all or team battle: each player's wins, as a 2v2 match's (a 1v1 run's are the score).
  const runWins = item.mode === "room" && item.room?.mode !== "1v1" && (item.matchIds?.length ?? 1) > 1;
  const showPlaces = item.room?.mode === "ffa" && !runWins;
  const note = matchNote(item);
  return (
    <TableRow>
      <TableCell>
        {/* A mod's match says which game (docs/design/every-game.md): its characters and stages are that build's. */}
        <div>
          {item.game ? `${buildName(item.game) ?? item.game} · ` : null}
          {modeLabel(item.mode, item.room?.mode)}
        </div>
        {note && (
          <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
            {note}
            {/* A room's best-of set (its games are this row), as the Rulesets page names its length. */}
            {item.room?.set?.bestOf ? ` · ${RulesetsPageMessages.summaryBestOf(item.room.set.bestOf)}` : null}
          </div>
        )}
        {item.room?.ruleset && <RulesetLink ruleset={item.room.ruleset} />}
        {compact && (
          <div style={{ fontSize: 12, color: "var(--text-secondary)", whiteSpace: "nowrap" }}>
            {monthDayHourFormat(new Date(item.createdAt))}
          </div>
        )}
      </TableCell>
      {!compact && <TableCell sx={{ whiteSpace: "nowrap" }}>{monthDayHourFormat(new Date(item.createdAt))}</TableCell>}
      {!compact && (
        <TableCell>
          {mine.map((p) => (
            <PlayerCell key={p.uid} player={p} />
          ))}
        </TableCell>
      )}
      <TableCell align="center" sx={{ fontWeight: "bold", whiteSpace: "nowrap" }}>
        {formatMatchScore(item, myUid)}
        {compact && <OwnRatingChange player={mine.find((p) => p.uid === myUid)} />}
        <NoWinGamesNote replays={replays} />
      </TableCell>
      <TableCell>
        {others.map((p) => (
          <PlayerCell key={p.uid} player={p} showPlace={showPlaces} showWins={item.mode === "twos" || runWins} />
        ))}
      </TableCell>
      <TableCell>
        <ReplaysCell replays={replays} />
      </TableCell>
    </TableRow>
  );
});

/** The player's own rating change under the score (the compact rows' "You" column). */
const OwnRatingChange = ({ player }: { player?: MatchHistoryPlayer }) => {
  if (!player) {
    return null;
  }
  if (player.ratingHidden) {
    return <div style={{ fontSize: 12, fontWeight: "normal", color: "var(--text-secondary)" }}>{HIDDEN_RATING}</div>;
  }
  if (player.ratingChange == null) {
    return null;
  }
  return (
    <div style={{ fontSize: 12, fontWeight: "normal", color: ratingChangeColor(player.ratingChange) }}>
      {formatRatingChange(player.ratingChange)}
    </div>
  );
};

/** A room game's published ruleset: its name, opening its page on the website (`/r/<code>`). */
const RulesetLink = ({ ruleset }: { ruleset: { code: string; name: string; version: number; link: string } }) => (
  <a
    href={ruleset.link}
    title={Messages.rulesetPage(ruleset.code)}
    onClick={(e) => {
      e.preventDefault();
      window.launcher.shell.openExternal(ruleset.link).catch(() => undefined);
    }}
    style={{ fontSize: 12, color: "var(--text-secondary)" }}
  >
    {ruleset.version > 0 ? `${ruleset.name} v${ruleset.version}` : ruleset.name}
  </a>
);

const PlayerCell = ({
  player,
  showPlace = false,
  showWins = false,
}: {
  player: MatchHistoryPlayer;
  showPlace?: boolean;
  /** A 2v2 match: the games the player's team won (the teams change every game). */
  showWins?: boolean;
}) => {
  const team = player.team;
  return (
    <div>
      {/* One flex row, centred: an inline dot beside the name's inline-flex box sat on the text's baseline,
          lower than the name (the rank badge sets that box's baseline). */}
      <div style={{ display: "flex", alignItems: "center", minWidth: 0 }}>
        {team != null && TEAM_COLORS[team] && (
          <span
            title={teamName(team)}
            aria-label={teamName(team)}
            style={{
              flexShrink: 0,
              width: 8,
              height: 8,
              borderRadius: "50%",
              marginRight: 6,
              backgroundColor: TEAM_COLORS[team],
            }}
          />
        )}
        <UserName
          user={{ ...player, displayName: playerName(player) }}
          showBadge={true}
          profileLink={player.displayName !== ""}
        />
        {showPlace && player.place != null && (
          <span style={{ marginLeft: 8, fontWeight: "bold", whiteSpace: "nowrap" }}>{formatPlace(player.place)}</span>
        )}
        {showWins && (
          <span style={{ marginLeft: 8, color: "var(--text-secondary)", whiteSpace: "nowrap" }}>
            {Messages.twosWins(player.wins)}
          </span>
        )}
      </div>
      {player.ratingHidden && (
        <div style={{ fontSize: 12, color: "var(--text-secondary)" }} title={Messages.ratingHidden()}>
          {HIDDEN_RATING}
        </div>
      )}
      {player.ratingBefore != null && player.ratingChange != null && (
        <div style={{ fontSize: 12 }}>
          <span style={{ color: "var(--text-secondary)" }}>{formatRating(player.ratingBefore)}</span>{" "}
          <span style={{ color: ratingChangeColor(player.ratingChange) }}>
            {formatRatingChange(player.ratingChange)}
          </span>
        </div>
      )}
    </div>
  );
};
