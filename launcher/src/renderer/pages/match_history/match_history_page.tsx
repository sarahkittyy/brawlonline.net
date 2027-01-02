import { kindsOfCharacter } from "@common/game_characters";
import { gameOfBuild, gameOfRecording, gameStageInfo } from "@common/game_stages";
import { buildName } from "@common/online_games";
import type { DateFilter, ReplayFilter } from "@database/filters/types";
import type { RenderJobInfo } from "@dolphin/types";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import DeleteIcon from "@mui/icons-material/Delete";
import ExpandLessIcon from "@mui/icons-material/ExpandLess";
import ExpandMoreIcon from "@mui/icons-material/ExpandMore";
import FolderIcon from "@mui/icons-material/Folder";
import MoreHorizIcon from "@mui/icons-material/MoreHoriz";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import MusicOffIcon from "@mui/icons-material/MusicOff";
import PlayCircleOutlineIcon from "@mui/icons-material/PlayCircleOutline";
import PlaylistPlayIcon from "@mui/icons-material/PlaylistPlay";
import StarIcon from "@mui/icons-material/Star";
import Button from "@mui/material/Button";
import Chip from "@mui/material/Chip";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import Typography from "@mui/material/Typography";
import type { FileResult, GameEnding, MatchReplay, PlayerInfo, ReplayService } from "@replays/types";
import type { UseQueryResult } from "@tanstack/react-query";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { clsx } from "clsx";
import React, { useCallback, useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import { CreateAppMessages } from "@/app/create.messages";
import { Checkbox } from "@/components/form/checkbox";
import { IconMenu } from "@/components/icon_menu";
import { InfiniteScrollContainer } from "@/components/infinite_scroll_container/infinite_scroll_container";
import { PagedListStatus } from "@/components/paged_list_status/paged_list_status";
import { RenderVideoIcon } from "@/components/render_video_icon";
import { UserName } from "@/components/user_name/user_name";
import { useDolphinActions } from "@/lib/dolphin/use_dolphin_actions";
import { useAccount } from "@/lib/hooks/use_account";
import { useCursorPages } from "@/lib/hooks/use_cursor_pages";
import { useReplayBrowserNavigation } from "@/lib/hooks/use_replay_browser_list";
import { useReplayPresenter, useReplays } from "@/lib/hooks/use_replays";
import { useSettings } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { LabIcon } from "@/lib/project_punch/lab_icon";
import { ProjectPunchMessages } from "@/lib/project_punch/project_punch.messages";
import { usePracticeInTraining } from "@/lib/project_punch/use_practice_in_training";
import {
  formatMatchScore,
  formatPlace,
  formatRating,
  formatRatingChange,
  matchNote,
  matchSides,
  modeLabel,
  playerName,
  RATING_DOWN_COLOR,
  RATING_UP_COLOR,
  ratingChangeColor,
  TEAM_COLORS,
  teamName,
} from "@/lib/ranked_format";
import { convertFrameCountToDurationString } from "@/lib/time";
import { useTournamentsShown } from "@/lib/tournaments/use_tournaments";
import { FolderButtons } from "@/pages/replays/folder_buttons/folder_buttons";
import { FileListMessages } from "@/pages/replays/replay_browser/file_list/file_list.messages";
import { useMatchRenders } from "@/pages/replays/replay_browser/file_list/use_match_renders";
import { ReplayBrowserMessages } from "@/pages/replays/replay_browser/replay_browser.messages";
import { ReplayFileMessages } from "@/pages/replays/replay_browser/replay_file/replay_file.messages";
import { HighlightListMessages } from "@/pages/replays/replay_file_stats/highlights/highlight_list.messages";
import { REPLAY_LIST, usePlaylistStore } from "@/pages/replays/replay_file_stats/highlights/highlight_nav";
import { useReplayListPlayer } from "@/pages/replays/replay_file_stats/highlights/highlight_playlist";
import { RecordingStockIcon, useRecordingCharacterIcon } from "@/pages/replays/replay_games";
import { RulesetsPageMessages } from "@/pages/rulesets/rulesets_page.messages";
import { useStageIcon } from "@/pages/rulesets/stages_section";
import { FighterPicker } from "@/pages/skins/fighter";
import { useServices } from "@/services";
import type { MatchHistoryFilter, MatchHistoryItem, MatchHistoryPlayer } from "@/services/backend/types";

import { FavoriteStar, fileNameOf } from "./favorite_replays";
import { ListModeSelect, LOCAL_MODES, WITHOUT_TOURNAMENTS } from "./list_mode_select";
import {
  leaveJump,
  setCharacter,
  setHideShortGames,
  setMode,
  setPlayers,
  useJumpedTo,
  useListView,
  useShownSets,
} from "./list_view";
import { MatchHistoryPageMessages as Messages } from "./match_history_page.messages";
import styles from "./match_history_page.module.css";
import type { LocalList, MatchSet, Me } from "./match_sets";
import {
  gameRecord,
  gamesByMatch,
  hasCharacter,
  headToHead,
  iWon,
  localGamesFilters,
  matchesWithCharacter,
  matchIdsOf,
  mergeSets,
  modeOfFile,
  nameOf,
  playerKey,
  roomRunsOf,
  sameTeams,
  sessionsOf,
  sidesOf,
  sideWon,
  viewerOf,
  winsByPlayer,
} from "./match_sets";
import { type TaggedPlayer, PlayerFilter, TaggedPicture } from "./player_filter";
import { type MatchHistoryRow, condenseRoomRuns, resultAmong } from "./room_runs";
import { TournamentLine, usePlayedSets } from "./tournament_line";

/**
 * Stage tiles shown on a set's row; the rest are "+N" (all of them show when the row is opened). A page under 900 px
 * shows one fewer (the last tile and the wide "+N" hide, the narrow "+N" shows), so the names have the room.
 */
const MAX_TILES = 4;

/** The games of no server set listed at once (newest first). */
const LOCAL_GAMES = 400;

/**
 * Matches & Replays (docs/design/match-history-and-replays.md): the player's sets, newest first, each the server's
 * match with its games on this computer as stage tiles; opened, the games' replays as the Replays list showed them.
 * Games of no server match (another account's, a friend's folder) are sets of their own among them; logged out, the
 * page is those alone. Tagging one player puts the record against them on top.
 */
export const MatchHistoryPage = React.memo(function MatchHistoryPage() {
  const user = useAccount((store) => store.user);
  const code = useAccount((store) => store.userData?.playKey?.connectCode ?? null);
  const me: Me = useMemo(() => ({ uid: user?.uid, code }), [user?.uid, code]);
  const navigate = useNavigate();
  const players = useListView((store) => store.players);
  const character = useListView((store) => store.character);
  const picked = useListView((store) => store.mode);
  const jump = useListView((store) => store.jump);
  const hideShortGames = useListView((store) => store.hideShortGames);
  const uid = user?.uid;
  const tournamentsShown = useTournamentsShown();
  const modes = !uid ? LOCAL_MODES : tournamentsShown ? undefined : WITHOUT_TOURNAMENTS;
  const mode = !modes || modes.includes(picked) ? picked : "all";

  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <h1 className={styles.title}>{CreateAppMessages.replays()}</h1>
        <ReplayCount />
        <span style={{ flex: 1 }} />
        <Button
          size="small"
          variant="outlined"
          className={styles.highlightsButton}
          startIcon={<StarIcon />}
          onClick={() => navigate("/main/replays/highlights")}
        >
          {ReplayBrowserMessages.highlightsTab()}
        </Button>
        <FolderButtons row={true} />
      </div>
      <div className={styles.filters}>
        <ListModeSelect value={mode} onChange={setMode} only={modes} />
        {/* (Nobody in an offline game is an account.) */}
        {uid && mode !== "offline" ? <PlayerFilter value={players} onChange={setPlayers} /> : null}
        <FighterPicker value={character} onChange={setCharacter} />
        {jump && (
          <Chip
            label={dateOf(jump.time)}
            onDelete={leaveJump}
            deleteIcon={<CloseRoundedIcon />}
            data-testid="replays-day"
          />
        )}
        {/* (Favorites lists what the player starred, whatever its length.) */}
        {mode !== "favorites" && (
          <Checkbox
            className={styles.hideShort}
            label={Messages.hideShortGames()}
            checked={hideShortGames}
            onChange={() => setHideShortGames(!hideShortGames)}
          />
        )}
      </div>
      {mode === "favorites" ? (
        <FavoriteSets me={me} myUid={uid} players={uid ? players : undefined} character={character} />
      ) : mode === "offline" ? (
        <OfflineSets me={me} myUid={uid} character={character} />
      ) : mode === "spectated" ? (
        <SpectatedSets me={me} myUid={uid} players={uid ? players : undefined} character={character} />
      ) : !uid ? (
        <EveryLocalSet me={me} character={character} />
      ) : (
        <MatchHistory uid={uid} me={me} players={players} character={character} mode={mode} />
      )}
    </div>
  );
});

/** The replay folders (Settings > Replays): every one's games are listed. */
const useReplayFolders = () => {
  const rootSlpPath = useSettings((store) => store.settings.rootSlpPath);
  const extraSlpPaths = useSettings((store) => store.settings.extraSlpPaths);
  return useMemo(() => [rootSlpPath, ...extraSlpPaths].filter(Boolean), [rootSlpPath, extraSlpPaths]);
};

/**
 * How many replays the launcher has from the replay folders, as the Replays page said over its list: every indexed
 * game, the ones this page lists its sets' games and the rest from. Counted again once the folders are indexed, when
 * the window regains focus (a game just played) and after a delete.
 */
const ReplayCount = () => {
  const { replayService } = useServices();
  const folders = useReplayFolders();
  const { data } = useQuery({
    queryKey: ["replayCount", folders],
    queryFn: async () => {
      // (Indexes the folders first, as the lookup by match does.)
      await replayService.findReplaysForMatches([], folders);
      const counts = await replayService.versionCounts();
      return counts.reduce((sum, c) => sum + c.count, 0);
    },
    refetchOnWindowFocus: "always",
    placeholderData: (previous) => previous,
  });
  return data ? (
    <span className={styles.replayCount} data-testid="replay-count">
      {ReplayBrowserMessages.totalReplayCount(data)}
    </span>
  ) : null;
};

/** The server's sets, with the games here; the record against a tagged player over them. */
const MatchHistory = ({
  uid,
  me,
  players,
  character,
  mode,
}: {
  uid: string;
  me: Me;
  players: TaggedPlayer[];
  character: number | null;
  mode: MatchHistoryFilter;
}) => {
  const opponent = players.map((p) => p.uid).join(",");
  // A player of the replays here alone has no set on the server with the account.
  const serverless = players.some((p) => p.uid == null);
  const codes = useMemo(() => players.map((p) => p.connectCode), [players]);
  const { backendService } = useServices();
  // The server doesn't know the characters: the matches with the one picked are found in the replays here, and the
  // server is asked for those.
  // So are the ones of the day jumped to (a highlight's Show in Replays), however far down the server's list.
  const jump = useListView((store) => store.jump);
  const day = jump?.day ?? null;
  const picking = character !== null || day !== null;
  const played = usePickedGames(character, codes, day);
  const wanted = useMemo(() => played && matchIdsOf(played, mode), [played, mode]);
  const fetchPage = useCallback(
    async (before: string | undefined) => {
      if (serverless) {
        return { items: [] as MatchHistoryItem[], next: null };
      }
      if (wanted) {
        const from = Number(before ?? 0);
        const end = from + MATCH_GAMES_GROUP;
        const matches = wanted.slice(from, end);
        const items: MatchHistoryItem[] = [];
        // (More than one page of them when room sets bring their other games.)
        for (let next: string | null | undefined; matches.length > 0 && next !== null; ) {
          const page = await backendService.fetchMatchHistory(mode, next, {
            matches,
            limit: 50,
            ...(opponent && { opponent }),
          });
          items.push(...page.matches);
          next = page.next;
        }
        return { items, next: end < wanted.length ? String(end) : null };
      }
      const page = await backendService.fetchMatchHistory(mode, before, opponent ? { opponent } : undefined);
      return { items: page.matches, next: page.next };
    },
    [backendService, mode, opponent, serverless, wanted],
  );
  // Fresh on every visit and when the window regains focus (a set settles while the player is in
  // Dolphin), like the rating above; else a set shows "In progress" until the launcher restarts.
  const pages = useCursorPages<MatchHistoryItem>({
    queryKey: ["matchHistory", uid, mode, opponent, serverless, character, day, wanted?.length, wanted?.[0]],
    fetchPage,
    enabled: !picking || wanted !== undefined,
    refresh: true,
  });
  // (A room set's games come with each of them, so two pages can have the same.)
  const items = useMemo(() => [...new Map(pages.items.map((m) => [m.matchId, m])).values()], [pages.items]);
  const isLoading = pages.isLoading || (picking && wanted === undefined);
  const found = useSetGames(items);
  // A room's games in a row with the same players are one row (bug report #387); a run cut by a page joins up as the
  // next page loads.
  const rows = useMemo(() => condenseRoomRuns(items), [items]);
  // Games of no server set are listed in All alone (their mode is only the file's name), with every tagged player in
  // them: the games the head-to-head counts besides the server's sets, and all a player of the replays alone has.
  // Spectated games are in their own tab.
  // The Rooms and Tournaments tabs take a room game the server has no match for into its room run or set, as All does
  // (roomRunsOf).
  const withLocal = mode === "all";
  const local = useLocalOnlyGames(
    withLocal || mode === "rooms" || mode === "tournaments",
    items.map((m) => m.matchId),
    codes,
    "own",
    character,
    day,
  );
  const playedSets = usePlayedSets(local);
  const joined = useMemo(() => {
    const runs = roomRunsOf(rows, found.games, local, playedSets);
    return local.filter((g) => runs.has(g.fullPath));
  }, [rows, found.games, local, playedSets]);
  const joinedEndings = useJoinedEndings(joined);
  const allSets = useMemo(
    () =>
      mergeSets({
        rows,
        games: found.games,
        endings: found.endings && { ...joinedEndings, ...found.endings },
        localOnly: withLocal ? local : joined,
        played: playedSets,
        complete: !pages.hasMore,
      }),
    [rows, found, local, joined, joinedEndings, playedSets, withLocal, pages.hasMore],
  );
  const sets = useShownSets(allSets);
  // The set jumped to can be on a later page of its day's.
  const looking = jump?.state === "looking" && !isLoading;
  const { hasMore, isLoadingMore, loadMore } = pages;
  useEffect(() => {
    if (looking && hasMore && !isLoadingMore) {
      loadMore();
    }
  }, [looking, hasMore, isLoadingMore, loadMore]);

  return (
    <div style={{ flex: 1, minHeight: 0 }}>
      <InfiniteScrollContainer
        onLoadMore={pages.loadMore}
        hasMore={pages.hasMore && !pages.error}
        isLoading={isLoading || pages.isLoadingMore}
        resetKey={`${mode}:${opponent}:${character}:${jump?.id}`}
        persistScrollId={`matchHistory:${uid}:${mode}:${opponent}:${character}:${jump?.id}`}
      >
        {players.length === 1 && <HeadToHead player={players[0]} me={me} myUid={uid} character={character} />}
        <SetList sets={sets} me={me} myUid={uid} isLoading={isLoading} />
        {!isLoading && !pages.error && sets.length === 0 && (allSets.length === 0 || !pages.hasMore) && (
          <Typography variant="body2" color="text.secondary" sx={{ padding: 2 }}>
            {!picking && allSets.length === 0 ? Messages.noMatches() : ReplayBrowserMessages.noSlpFilesFound()}
          </Typography>
        )}
        <PagedListStatus pages={pages} />
      </InfiniteScrollContainer>
    </div>
  );
};

type LocalListProps = { me: Me; myUid?: string; players?: TaggedPlayer[]; character: number | null };

const useCodes = (players: TaggedPlayer[] | undefined) =>
  useMemo(() => (players ?? []).map((p) => p.connectCode), [players]);

/** Logged out: every game on this computer. */
const EveryLocalSet = ({ me, character }: LocalListProps) => {
  const jump = useListView((store) => store.jump);
  return (
    <LocalSets
      me={me}
      games={useLocalOnlyGames(true, [], [], undefined, character, jump?.day)}
      listId={`local:${character}:${jump?.id}`}
      empty={ReplayBrowserMessages.noSlpFilesFound()}
    />
  );
};

/** The offline games here (bug report #1278). */
const OfflineSets = ({ me, myUid, character }: LocalListProps) => {
  const jump = useListView((store) => store.jump);
  return (
    <LocalSets
      me={me}
      myUid={myUid}
      games={useLocalOnlyGames(true, [], [], "offline", character, jump?.day)}
      listId={`offline:${character}:${jump?.id}`}
      empty={ReplayBrowserMessages.noSlpFilesFound()}
    />
  );
};

/** The spectated games here, with every tagged player. */
const SpectatedSets = ({ me, myUid, players, character }: LocalListProps) => {
  const codes = useCodes(players);
  const jump = useListView((store) => store.jump);
  const games = useLocalOnlyGames(true, [], codes, "spectated", character, jump?.day);
  return (
    <LocalSets
      me={me}
      myUid={myUid}
      games={games}
      listId={`spectated:${codes.join(",")}:${character}:${jump?.id}`}
      empty={ReplayBrowserMessages.noSlpFilesFound()}
    />
  );
};

/** The sets with a starred game (bug report #965), spectated ones too, with every tagged player. */
const FavoriteSets = ({ me, myUid, players, character }: LocalListProps) => {
  const codes = useCodes(players);
  const starred = useFavoriteGames(codes);
  const games = useMemo(
    () => (starred && character !== null ? matchesWithCharacter(starred, character) : starred),
    [starred, character],
  );
  if (!games) {
    return null;
  }
  return (
    <LocalSets
      me={me}
      myUid={myUid}
      games={games}
      listId={`favorites:${codes.join(",")}:${character}`}
      everyLength={true}
      empty={codes.length > 0 || character !== null ? ReplayBrowserMessages.noSlpFilesFound() : Messages.noFavorites()}
    />
  );
};

/** Sets of games on this computer alone. */
const LocalSets = ({
  me,
  myUid,
  games,
  listId,
  empty,
  everyLength = false,
}: {
  me: Me;
  myUid?: string;
  games: FileResult[];
  listId: string;
  /** Said when there are none. */
  empty: string;
  /** Short games too, whatever Hide short games says. */
  everyLength?: boolean;
}) => {
  const played = usePlayedSets(games);
  const all = useMemo(
    () => mergeSets({ rows: [], games: new Map(), localOnly: games, played, complete: true }),
    [games, played],
  );
  const shown = useShownSets(all);
  const sets = everyLength ? all : shown;
  return (
    <div style={{ flex: 1, minHeight: 0 }}>
      <InfiniteScrollContainer
        onLoadMore={() => undefined}
        hasMore={false}
        isLoading={false}
        resetKey={listId}
        persistScrollId={`matchHistory:${listId}`}
      >
        <SetList sets={sets} me={me} myUid={myUid} />
        {sets.length === 0 && (
          <Typography variant="body2" color="text.secondary" sx={{ padding: 2 }}>
            {empty}
          </Typography>
        )}
      </InfiniteScrollContainer>
    </div>
  );
};

/** The sets, split into play sessions (a date and the hours over each). */
const SetList = ({
  sets,
  me,
  myUid,
  isLoading = false,
}: {
  sets: MatchSet[];
  me: Me;
  myUid: string | undefined;
  /** The server's sets are still to come: a game listed on its own may be one of theirs. */
  isLoading?: boolean;
}) => {
  const open = useListView((store) => store.open);
  const toggle = useCallback(
    (key: string) =>
      useListView.setState((s) => {
        const next = new Set(s.open);
        if (!next.delete(key)) {
          next.add(key);
        }
        return { open: next };
      }),
    [],
  );
  // The game jumped to: its set opened, then its row comes into view (useJumpedTo).
  const jump = useListView((store) => store.jump);
  useEffect(() => {
    if (jump?.state !== "looking" || isLoading) {
      return;
    }
    const set = sets.find((s) => s.games.some((g) => g.fullPath === jump.path));
    if (set) {
      useListView.setState((s) => ({ open: new Set(s.open).add(set.key), jump: { ...jump, state: "found" } }));
    }
  }, [jump, isLoading, sets]);
  const sessions = useMemo(() => sessionsOf(sets), [sets]);
  return (
    <>
      {sessions.map((session) => (
        <section key={session[0].key} className={styles.session}>
          <SessionHead sets={session} />
          {session.map((set) => (
            <MatchRow key={set.key} set={set} me={me} myUid={myUid} open={open.has(set.key)} onToggle={toggle} />
          ))}
        </section>
      ))}
    </>
  );
};

const dateOf = (time: Date | number) =>
  new Date(time).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });

/** A session's date, and from when to when it was played. */
const SessionHead = ({ sets }: { sets: MatchSet[] }) => {
  const last = new Date(sets[0].time);
  const first = new Date(sets[sets.length - 1].time);
  const time = (d: Date) => d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  return (
    <div className={styles.sessionHead}>
      <span className={styles.sessionDate}>{dateOf(last)}</span>
      <span className={styles.sessionHours}>{sets.length > 1 ? `${time(first)} – ${time(last)}` : time(last)}</span>
      <span className={styles.sessionLine} />
    </div>
  );
};

/** The matches whose games are looked up together: a page of the list (MATCH_HISTORY_PAGE_SIZE). */
const MATCH_GAMES_GROUP = 20;

type FoundGames = { endings: Record<string, MatchReplay[]>; games: FileResult[] };

/** The groups' lookups as one: every match found so far (`endings` undefined until a group has answered). */
const combineSetGames = (results: UseQueryResult<FoundGames>[]) => {
  const found = results.filter((r) => r.data != null).map((r) => r.data!);
  return {
    endings:
      found.length > 0
        ? (Object.assign({}, ...found.map((f) => f.endings)) as Record<string, MatchReplay[]>)
        : undefined,
    games: gamesByMatch(found.flatMap((f) => f.games)),
  };
};

/**
 * The games on this computer of each listed match (docs/design/replays.md §9.2): every player's Dolphin saves the
 * games it played, with the match id in the file, so the server's match id finds them in the replay folders. Looked
 * up a page of matches at a time, so a page loaded further down looks up its own matches alone; the newest page again
 * when the window regains focus (a set just played), not every page loaded (board card, 2026-12-15); all again when
 * the folders change.
 */
const useSetGames = (items: MatchHistoryItem[]) => {
  const { replayService } = useServices();
  const folders = useReplayFolders();
  const groups = useMemo(() => {
    const ids = items.map((m) => m.matchId);
    const out: string[][] = [];
    for (let at = 0; at < ids.length; at += MATCH_GAMES_GROUP) {
      out.push(ids.slice(at, at + MATCH_GAMES_GROUP));
    }
    return out;
  }, [items]);
  return useQueries({
    queries: groups.map((matchIds, i) => ({
      queryKey: ["setGames", matchIds, folders],
      queryFn: async (): Promise<FoundGames> => {
        // (Indexes the folders first: only files the database has can be found by match.)
        const endings = await replayService.findReplaysForMatches(matchIds, folders);
        const found = Object.keys(endings);
        const games =
          found.length > 0 ? await replayService.listGames([{ type: "session", sessionIds: found }], 500) : [];
        return { endings, games };
      },
      refetchOnWindowFocus: i === 0 ? ("always" as const) : false,
    })),
    combine: combineSetGames,
  });
};

/** Games asked for at once (listGames' most). */
const MOST_GAMES = 2000;

/** The filter that finds the games with a character (hasCharacter keeps the ones it is that in their own game). */
const characterFilter = (character: number): ReplayFilter => ({
  type: "player",
  characterIds: kindsOfCharacter(character),
});

/** The player's own games here with the character picked or of a day, and every player of `codes`, newest first
 * (undefined until known, and when neither is picked). */
const usePickedGames = (
  character: number | null,
  codes: readonly string[],
  day: DateFilter | null,
): FileResult[] | undefined => {
  const { replayService } = useServices();
  const folders = useReplayFolders();
  const { data } = useQuery({
    queryKey: ["pickedGames", character, codes, day, folders],
    queryFn: async () => {
      // (Indexes the folders, as the lookup by match does.)
      await replayService.findReplaysForMatches([], folders);
      const filters = [
        ...localGamesFilters([], codes, "own"),
        ...(character !== null ? [characterFilter(character)] : []),
        ...(day ? [day] : []),
      ];
      const games = await replayService.listGames(filters, MOST_GAMES);
      return character !== null ? games.filter((g) => hasCharacter(g, character)) : games;
    },
    enabled: character !== null || day !== null,
    refetchOnWindowFocus: "always",
  });
  return character !== null || day !== null ? data : undefined;
};

/** These games with the others here of their matches. */
const withTheirMatches = async (replayService: ReplayService, games: FileResult[]): Promise<FileResult[]> => {
  const sessionIds = [...new Set(games.map((g) => g.game.sessionId ?? ""))].filter(Boolean);
  const sets =
    sessionIds.length > 0 ? await replayService.listGames([{ type: "session", sessionIds }], MOST_GAMES) : [];
  const listed = new Set(sets.map((g) => g.fullPath));
  return [...sets, ...games.filter((g) => !listed.has(g.fullPath))];
};

/**
 * The games here of no listed server match (all of them when `known` is empty) that every player of `codes` played in,
 * newest first: those of a `list`, or every one (localGamesFilters).
 * With a `character`, the matches it was played in; with a `day`, the matches of it.
 */
const useLocalOnlyGames = (
  enabled: boolean,
  known: string[],
  codes: readonly string[] = [],
  list?: LocalList,
  character: number | null = null,
  day: DateFilter | null = null,
): FileResult[] => {
  const { replayService } = useServices();
  const folders = useReplayFolders();
  const { data } = useQuery({
    queryKey: ["localOnlyGames", known, codes, list, character, day, folders],
    queryFn: async () => {
      // (Indexes the folders, as the lookup by match does.)
      await replayService.findReplaysForMatches([], folders);
      const filters = localGamesFilters(known, codes, list);
      if (day) {
        return withTheirMatches(replayService, await replayService.listGames([...filters, day], MOST_GAMES));
      }
      if (character === null) {
        return replayService.listGames(filters, LOCAL_GAMES);
      }
      const games = await replayService.listGames([...filters, characterFilter(character)], LOCAL_GAMES);
      return withTheirMatches(
        replayService,
        games.filter((g) => hasCharacter(g, character)),
      );
    },
    enabled,
    refetchOnWindowFocus: "always",
    placeholderData: (previous) => previous,
  });
  return enabled ? data ?? [] : [];
};

/**
 * The games here of every set with a starred game, with every player of `codes` (undefined until known). The ones
 * unstarred while the list is open stay in it (starred again in a click), as on the Highlights page.
 */
const useFavoriteGames = (codes: readonly string[]): FileResult[] | undefined => {
  const { replayService } = useServices();
  const folders = useReplayFolders();
  const favorites = useSettings((store) => store.settings.favoriteReplays);
  const [opened] = useState(favorites);
  const paths = useMemo(() => [...new Set([...opened, ...favorites])].sort(), [opened, favorites]);
  const { data } = useQuery({
    queryKey: ["favoriteGames", paths, codes, folders],
    queryFn: async () => {
      if (paths.length === 0) {
        return [];
      }
      // (Indexes the folders, as the lookup by match does.)
      await replayService.findReplaysForMatches([], folders);
      const fileNames = [...new Set(paths.map(fileNameOf))];
      const named = await replayService.listGames(
        [{ type: "fileName", fileNames }, ...codes.map((connectCode) => ({ type: "player" as const, connectCode }))],
        MOST_GAMES,
      );
      // (Another folder's file of the same name is not starred.)
      return withTheirMatches(
        replayService,
        named.filter((g) => paths.includes(g.fullPath)),
      );
    },
    refetchOnWindowFocus: "always",
    placeholderData: (previous) => previous,
  });
  return data;
};

/** How the room games joined to a room run here ended (roomRunsOf): a quit, mostly, which the score's note names. */
const useJoinedEndings = (games: FileResult[]): Record<string, MatchReplay[]> | undefined => {
  const { replayService } = useServices();
  const folders = useReplayFolders();
  const ids = useMemo(() => [...new Set(games.map((g) => g.game.sessionId ?? ""))].filter(Boolean).sort(), [games]);
  const { data } = useQuery({
    queryKey: ["joinedEndings", ids, folders],
    queryFn: () => replayService.findReplaysForMatches(ids, folders),
    enabled: ids.length > 0,
    placeholderData: (previous) => previous,
  });
  return ids.length > 0 ? data : undefined;
};

/** The head-to-head's server pages (50 sets each): the record covers the newest 500 sets with the player. */
const HEAD_TO_HEAD_PAGES = 10;

/**
 * The record against one tagged player, sets big, games under: the server's sets with them (every mode), and the games
 * on this computer of no server set. With a `character`, the matches here it was played in, as the list.
 */
const HeadToHead = ({
  player,
  me,
  myUid,
  character,
}: {
  player: TaggedPlayer;
  me: Me;
  myUid: string;
  character: number | null;
}) => {
  const { backendService, replayService } = useServices();
  const { data } = useQuery({
    queryKey: ["headToHead", player.uid, player.connectCode, myUid, me.code, character],
    queryFn: async () => {
      if (character !== null) {
        const all = await replayService.listGames([{ type: "player", connectCode: player.connectCode }], MOST_GAMES);
        return headToHead(matchesWithCharacter(all, character), me, player.connectCode);
      }
      const items: MatchHistoryItem[] = [];
      let before: string | undefined;
      // (A player of the replays here alone has no server sets with the account.)
      for (let page = 0; player.uid != null && page < HEAD_TO_HEAD_PAGES; page++) {
        const next = await backendService.fetchMatchHistory("all", before, { opponent: player.uid, limit: 50 });
        items.push(...next.matches);
        before = next.next ?? undefined;
        if (!before) {
          break;
        }
      }
      const known = new Set(items.map((m) => m.matchId));
      const games = await replayService.listGames([{ type: "player", connectCode: player.connectCode }], MOST_GAMES);
      const record = headToHead(
        games.filter((g) => !known.has(g.game.sessionId ?? "")),
        me,
        player.connectCode,
      );
      for (const row of condenseRoomRuns(items)) {
        const score = setScore(row, myUid);
        if (score) {
          record.sets[0] += score[0] > score[1] ? 1 : 0;
          record.sets[1] += score[1] > score[0] ? 1 : 0;
          record.games[0] += score[0];
          record.games[1] += score[1];
        }
      }
      return record;
    },
  });
  const record = data ?? { sets: [0, 0] as [number, number], games: [0, 0] as [number, number] };
  const total = record.games[0] + record.games[1];
  return (
    <div className={styles.headToHead}>
      <div className={styles.h2hPlayer}>
        <TaggedPicture player={player} size={44} />
        <div style={{ minWidth: 0 }}>
          <div className={styles.h2hName}>{player.displayName}</div>
        </div>
      </div>
      <div className={styles.h2hRecord}>
        <div className={styles.h2hSets}>
          <span style={{ color: RATING_UP_COLOR }}>{record.sets[0]}</span>
          <span className={styles.dim}> - </span>
          <span style={{ color: RATING_DOWN_COLOR }}>{record.sets[1]}</span>
        </div>
        {total > 0 && (
          <div className={styles.h2hBar}>
            <span style={{ flex: record.games[0], background: RATING_UP_COLOR }} />
            <span style={{ flex: record.games[1], background: RATING_DOWN_COLOR }} />
          </div>
        )}
        <div className={styles.h2hGames}>
          <span style={{ color: RATING_UP_COLOR }}>{record.games[0]}</span>
          {" - "}
          <span style={{ color: RATING_DOWN_COLOR }}>{record.games[1]}</span>
        </div>
      </div>
    </div>
  );
};

/** Whether the set went the player's way: from the server's score, else from the games here. */
function setResult(set: MatchSet, me: Me, myUid: string | undefined): "win" | "loss" | "draw" | null {
  const item = set.item;
  const players = item ? item.players.map((p) => p.uid) : set.games[0]?.game.players.map((p) => p.userId) ?? [];
  // A tournament's set went as its bracket says (a forfeit's winner can be behind in games).
  const result = resultAmong(set.tournament, players);
  if (result && me.uid && players.includes(me.uid)) {
    const mine = item?.players.find((p) => p.uid === me.uid)?.team;
    const won = item?.players.some(
      (p) => result.winners.includes(p.uid) && (p.uid === me.uid || (mine != null && p.team === mine)),
    );
    return won || result.winners.includes(me.uid) ? "win" : "loss";
  }
  if (!item) {
    const [won, lost] = gameRecord(set.games, me);
    return won + lost === 0 ? null : won > lost ? "win" : won < lost ? "loss" : "draw";
  }
  const score = setScore(item, myUid);
  if (!score) {
    return null;
  }
  const [mine, theirs] = score;
  return mine > theirs ? "win" : mine < theirs ? "loss" : "draw";
}

/**
 * A server set's games for the player and against them (the most any other side won; a free-for-all room game is 1 - 0
 * for first place, else 0 - 1). Null when the player is not in it or has no place yet.
 */
function setScore(
  item: MatchHistoryItem & Partial<Pick<MatchHistoryRow, "matchIds">>,
  myUid: string | undefined,
): [number, number] | null {
  const [mine, others] = matchSides(item, myUid);
  const self = mine.find((p) => p.uid === myUid);
  if (!self) {
    return null;
  }
  if (item.mode === "room" && item.room?.mode === "ffa" && (item.matchIds?.length ?? 1) === 1) {
    return self.place == null ? null : self.place === 1 ? [1, 0] : [0, 1];
  }
  // The teams may change from game to game (a 2v2 match, a room run with random teams), so the others' wins say nothing.
  const teamGames = item.mode === "twos" ? item.games ?? 0 : item.room?.mode === "teams" ? item.games : undefined;
  const theirs = teamGames != null ? Math.max(teamGames - self.wins, 0) : Math.max(0, ...others.map((p) => p.wins));
  return [self.wins, theirs];
}

/**
 * A set: the mode and time, the other players, the score, a stage tile for each game here, the star, Play (the set's
 * games in order) and the arrow that lists its games. A set of one game here has no arrow (OneGameSet).
 */
export const MatchRow = React.memo(function MatchRow({
  set,
  me,
  myUid,
  open = false,
  onToggle,
}: {
  set: MatchSet;
  me: Me;
  myUid: string | undefined;
  open?: boolean;
  onToggle?: (key: string) => void;
}) {
  const result = setResult(set, me, myUid);
  // The tiles' frames: the player's games won and lost, else the side of a set of two others that won it.
  const viewer = useMemo(() => (set.item ? me : viewerOf(set.games, me)), [set.item, set.games, me]);
  const playInList = useReplayListPlayer();
  const paths = set.games.map((g) => g.fullPath);
  const toggle = () => onToggle?.(set.key);
  if (set.games.length === 1) {
    return <OneGameSet set={set} me={me} myUid={myUid} result={result} />;
  }
  return (
    <div className={clsx(styles.set, open && styles.setOpen)} data-result={result ?? undefined}>
      <div
        className={clsx(styles.setRow, set.tournament && styles.tournamentRow)}
        // Only a click on the row itself: a player's hover card and menu are portals, whose clicks React bubbles here.
        onClick={set.games.length > 0 ? (e) => e.currentTarget.contains(e.target as Node) && toggle() : undefined}
      >
        {set.tournament && <TournamentLine set={set.tournament} />}
        {set.item ? (
          <ServerSet item={set.item} myUid={myUid} replays={set.replays} games={set.games} />
        ) : (
          <LocalSet games={set.games} me={me} time={set.time} tournament={set.tournament} />
        )}
        <div className={styles.tiles} data-part="tiles">
          {set.games.length > 0 ? (
            <>
              {set.games.slice(0, MAX_TILES).map((game, i) => (
                <StageTile
                  key={game.fullPath}
                  game={game}
                  me={viewer}
                  className={i === MAX_TILES - 1 ? styles.lastTile : undefined}
                />
              ))}
              {set.games.length > MAX_TILES && (
                <span className={clsx(styles.more, styles.moreWide)}>+{set.games.length - MAX_TILES}</span>
              )}
              {set.games.length > MAX_TILES - 1 && (
                <span className={clsx(styles.more, styles.moreNarrow)}>+{set.games.length - MAX_TILES + 1}</span>
              )}
            </>
          ) : (
            <Tooltip title={Messages.noReplaysHint()}>
              <span className={styles.notHere}>{Messages.noReplays()}</span>
            </Tooltip>
          )}
        </div>
        <div className={styles.setButtons} onClick={(e) => e.stopPropagation()}>
          {set.games.length > 0 && (
            <>
              <FavoriteStar games={set.games} />
              <Tooltip title={HighlightListMessages.play()}>
                <IconButton size="small" onClick={() => void playInList(paths, paths[0])}>
                  <PlaylistPlayIcon />
                </IconButton>
              </Tooltip>
              <IconButton size="small" onClick={toggle}>
                {open ? <ExpandLessIcon /> : <ExpandMoreIcon />}
              </IconButton>
            </>
          )}
        </div>
      </div>
      {open && <SetGames games={set.games} me={me} />}
    </div>
  );
});

/**
 * A set with one game here: nothing to open, so the game's line is the row, and it looks like one: flat and lower than
 * a set's card, its stage's picture faded in behind its right side (the stage's name on hover) where a set has its
 * tiles, the game's length (or the render's progress, a click cancels it), then the star, Render (as a set's games have it),
 * Practice in Training (a Project+ game's, as a set's games have it), Play and the "..." menu (Reveal location, Delete)
 * where a set has Play and the arrow. A click opens the game's stats page.
 */
const OneGameSet = ({
  set,
  me,
  myUid,
  result,
}: {
  set: MatchSet;
  me: Me;
  myUid: string | undefined;
  result: ReturnType<typeof setResult>;
}) => {
  const file = set.games[0];
  const game = file.game;
  const actions = useGameActions(set.games);
  const practiceInTraining = usePracticeInTraining();
  const practicable = isPracticable(file);
  const { ref, jumpedTo } = useJumpedTo(file.fullPath);
  const render = actions.renders.get(file.fullPath);
  const stageIconOf = useStageIcon(gameOfBuild(game.gameBuild) ?? undefined);
  const stage = game.stageId != null ? gameStageInfo(gameOfRecording(game.gameBuild).id, game.stageId) : undefined;
  const picture = game.stageId != null ? stageIconOf(game.stageId) : undefined;
  const playing = usePlaylistStore((store) => store.source === REPLAY_LIST && store.current?.path === file.fullPath);
  return (
    <div
      ref={ref}
      className={clsx(
        styles.set,
        styles.oneGameSet,
        practicable && styles.oneGamePractice,
        playing && styles.setPlaying,
        jumpedTo && styles.jumpedTo,
      )}
      data-result={result ?? undefined}
    >
      {picture ? <img className={styles.oneGameStage} src={picture} alt="" draggable={false} /> : null}
      <div
        className={clsx(styles.setRow, set.tournament && styles.tournamentRow)}
        // Only a click on the row itself: the menu and a player's hover card are portals, whose clicks React bubbles.
        {...rowButton((e) => e.currentTarget.contains(e.target as Node) && actions.select(0))}
        {...rowMenu((at) => actions.openRowMenu(0, at))}
        data-part="game"
      >
        {set.tournament && <TournamentLine set={set.tournament} />}
        {set.item ? (
          <ServerSet item={set.item} myUid={myUid} replays={set.replays} games={set.games} />
        ) : (
          <LocalSet games={set.games} me={me} time={set.time} tournament={set.tournament} />
        )}
        <Tooltip title={stage?.name ?? ReplayFileMessages.unknownStage()}>
          <div className={clsx(styles.tiles, styles.oneGame)} data-part="tiles">
            {render ? (
              <span
                className={styles.renderNote}
                onClick={(e) => {
                  e.stopPropagation();
                  actions.cancelRender(render);
                }}
              >
                {renderLabelOf(render)}
              </span>
            ) : game.lastFrame != null ? (
              convertFrameCountToDurationString(game.lastFrame, "long")
            ) : null}
          </div>
        </Tooltip>
        <div className={styles.setButtons} onClick={(e) => e.stopPropagation()}>
          <FavoriteStar games={set.games} />
          <Tooltip title={renderLabelOf(render)}>
            <IconButton size="small" onClick={(e) => actions.openRender(0, e.currentTarget)}>
              <RenderVideoIcon />
            </IconButton>
          </Tooltip>
          {practicable && (
            <Tooltip title={ProjectPunchMessages.practice()}>
              <IconButton size="small" onClick={() => void practiceInTraining(file.fullPath)}>
                <LabIcon />
              </IconButton>
            </Tooltip>
          )}
          <Tooltip title={ReplayFileMessages.launchReplay()}>
            <IconButton size="small" onClick={() => actions.play(0)}>
              <PlayCircleOutlineIcon />
            </IconButton>
          </Tooltip>
          <Tooltip title={ReplayFileMessages.moreOptions()}>
            <IconButton size="small" onClick={(e) => actions.openMenu(0, e.currentTarget)}>
              <MoreHorizIcon />
            </IconButton>
          </Tooltip>
        </div>
      </div>
      {actions.menus}
    </div>
  );
};

/** A server set's mode, time, players (the others; in a team battle everyone, by side) and score. */
const ServerSet = ({
  item,
  myUid,
  replays,
  games,
}: {
  item: MatchHistoryItem & Partial<Pick<MatchHistoryRow, "matchIds">>;
  myUid: string | undefined;
  replays: MatchReplay[] | null;
  games: FileResult[];
}) => {
  // A room's team battle: my teammates on my side. A free-for-all: everyone else's place.
  const [mine, others] = matchSides(item, myUid);
  const inTeams = item.mode === "twos" || (item.mode === "room" && item.room?.mode === "teams");
  // Teams that changed from game to game (room_runs.ts, a 2v2 match) have no sides: everyone, me first.
  const sides = inTeams && mine[0]?.team != null && others.length > 0 ? [mine, others] : undefined;
  // A room run's free-for-all or team battle: each player's wins, as a 2v2 match's (a 1v1 run's are the score).
  const runWins = item.mode === "room" && item.room?.mode !== "1v1" && (item.matchIds?.length ?? 1) > 1;
  const showPlaces = item.room?.mode === "ffa" && !runWins;
  const tournament = item.room?.tournament;
  // (A tournament's set is no room of anybody's: its length alone.)
  const note = tournament ? null : matchNote(item);
  const fromBracket = resultAmong(
    tournament,
    item.players.map((p) => p.uid),
  );
  const bestOf = item.room?.set?.bestOf ? RulesetsPageMessages.summaryBestOf(item.room.set.bestOf) : null;
  return (
    <>
      <div className={styles.mode} data-part="mode">
        {/* A mod's match says which game (docs/design/every-game.md): its characters and stages are that build's. */}
        <div className={styles.modeName}>
          {item.game ? `${buildName(item.game) ?? item.game} · ` : null}
          {modeLabel(item.mode, item.room?.mode)}
        </div>
        {/* A room's best-of set (its games are this row), as the Rulesets page names its length. */}
        {(note || bestOf) && <div className={styles.small}>{[note, bestOf].filter(Boolean).join(" · ")}</div>}
        {item.room?.ruleset && <RulesetLink ruleset={item.room.ruleset} />}
        <div className={styles.small}>{timeOf(Date.parse(item.createdAt))}</div>
      </div>
      {/* (Not a stop on the whole column, the row's widest: the names' buttons stop their own clicks.) */}
      <div className={clsx(styles.players, inTeams && !sides && styles.everyone)} data-part="players">
        {sides
          ? sides.map((side) => (
              <TeamSide key={side[0].uid} team={side[0].team}>
                {side.map((p) => (
                  <PlayerCell key={p.uid} player={p} fighter={fighterOf(games, p)} />
                ))}
              </TeamSide>
            ))
          : (inTeams ? [...mine, ...others] : others).map((p) => (
              <PlayerCell
                key={p.uid}
                player={p}
                fighter={fighterOf(games, p)}
                showPlace={showPlaces}
                showWins={item.mode === "twos" || (runWins && !tournament)}
              />
            ))}
      </div>
      <div className={styles.score} data-part="score">
        <div className={styles.scoreValue}>{formatMatchScore(item, myUid)}</div>
        <OwnRatingChange player={mine.find((p) => p.uid === myUid)} />
        {/* (Not beside a bracket's result, which can count a game that was quit.) */}
        <NoWinGamesNote replays={fromBracket ? null : replays} />
      </div>
    </>
  );
};

/**
 * A set of games of no server match, as the files say: its mode (the file's name), the time, the other players (every
 * player when the account did not play, or in a team battle, by side) and the score.
 */
const LocalSet = ({
  games,
  me,
  time,
  tournament,
}: {
  games: FileResult[];
  me: Me;
  time: number;
  /** The tournament's set it was: its bracket's result is the score. */
  tournament?: MatchSet["tournament"];
}) => {
  const first = games[0];
  const mine = myPortOf(first, me);
  const myKey = mine != null ? playerKey(first.game.players.find((p) => p.port === mine)!) : undefined;
  const sides = winsByPlayer(games);
  const result = resultAmong(
    tournament,
    first.game.players.map((p) => p.userId),
  );
  const wonIt = ({ player }: (typeof sides)[number]) => Number(result?.winners.includes(player.userId ?? "") ?? false);
  const others = sides
    .filter((s) => playerKey(s.player) !== myKey)
    .sort((a, b) => wonIt(b) - wonIt(a) || b.wins - a.wins);
  // A team battle's sides, mine first; teams that changed from game to game have none (everyone, me first).
  const inTeams = first.game.isTeams && first.game.players.length > 2;
  const teams = inTeams && games.every((g) => sameTeams(g, first)) ? sidesOf(first, mine) : undefined;
  const listed = inTeams ? [...sides.filter((s) => playerKey(s.player) === myKey), ...others] : others;
  const [won, lost] = !result
    ? gameRecord(games, me)
    : me.uid && result.winners.includes(me.uid)
    ? result.score
    : [result.score[1], result.score[0]];
  const recordedOn = gameOfRecording(first.game.gameBuild);
  const mode = modeOfFile(first.fileName);
  const count = first.game.players.length;
  const roomMode = first.game.isTeams ? "teams" : count > 2 ? "ffa" : "1v1";
  // Not the player's: both sides' wins in the order listed (the winner first, green; the other red); a
  // free-for-all's beside each name.
  const score =
    myKey != null ? (
      `${won} - ${lost}`
    ) : others.length === 2 ? (
      <WinnerFirstScore wins={result?.score ?? [others[0].wins, others[1].wins]} />
    ) : null;
  return (
    <>
      <div className={styles.mode} data-part="mode">
        <div className={styles.modeName}>
          {recordedOn.name ? `${recordedOn.name}${mode ? " · " : ""}` : null}
          {mode ? modeLabel(mode, roomMode) : null}
        </div>
        <div className={styles.small}>{timeOf(time)}</div>
      </div>
      <div className={clsx(styles.players, inTeams && !teams && styles.everyone)} data-part="players">
        {teams
          ? teams.map((side) => (
              <TeamSide key={side[0].port} team={side[0].teamId}>
                {side.map((player) => (
                  <LocalPlayer
                    key={player.port}
                    build={first.game.gameBuild}
                    player={player}
                    wins={
                      score == null ? sides.find((s) => playerKey(s.player) === playerKey(player))?.wins : undefined
                    }
                  />
                ))}
              </TeamSide>
            ))
          : listed.map(({ player, wins }) => (
              <LocalPlayer
                key={playerKey(player)}
                build={first.game.gameBuild}
                player={player}
                wins={score == null || inTeams ? wins : undefined}
              />
            ))}
      </div>
      <div className={styles.score} data-part="score">
        {score && (myKey == null || won + lost > 0) ? <div className={styles.scoreValue}>{score}</div> : null}
      </div>
    </>
  );
};

/** A player of a set of no server match: their character, name and (with `wins`) the games they won. */
const LocalPlayer = ({ build, player, wins }: { build: string | undefined; player: PlayerInfo; wins?: number }) => (
  <div className={styles.player}>
    <FighterIcon build={build} player={player} />
    <span className={styles.playerName}>{nameOf(player)}</span>
    {wins != null && <span className={styles.small}>{Messages.twosWins(wins)}</span>}
  </div>
);

/** One side of a team battle: its players under each other, its colour down their left. */
const TeamSide = ({ team, children }: { team: number | null | undefined; children: React.ReactNode }) => {
  const color = team != null ? TEAM_COLORS[team] : undefined;
  return (
    <div className={styles.side} data-part="side">
      <span
        className={styles.sideBar}
        title={color ? teamName(team!) : undefined}
        aria-label={color ? teamName(team!) : undefined}
        style={{ backgroundColor: color }}
      />
      <div className={styles.sidePlayers}>{children}</div>
    </div>
  );
};

/** Two other players' score, the winner's games first: green and red, as the player's own score shows. */
const WinnerFirstScore = ({ wins: [first, second] }: { wins: [number, number] }) => {
  const decided = first !== second;
  return (
    <>
      <span style={decided ? { color: RATING_UP_COLOR } : undefined}>{first}</span>
      {" - "}
      <span style={decided ? { color: RATING_DOWN_COLOR } : undefined}>{second}</span>
    </>
  );
};

const myPortOf = (game: FileResult, me: Me): number | undefined =>
  game.game.players.find((p) => (me.uid && p.userId === me.uid) || (me.code && p.connectCode === me.code))?.port;

/** A set's time of day (its date is over its session). */
const timeOf = (time: number) => new Date(time).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });

/** A server player's character in the set's last game here, if any is. */
const fighterOf = (
  games: FileResult[],
  player: MatchHistoryPlayer,
): { build?: string; player: PlayerInfo } | undefined => {
  for (let i = games.length - 1; i >= 0; i--) {
    const found = games[i].game.players.find(
      (p) => (p.userId && p.userId === player.uid) || (p.connectCode && p.connectCode === player.connectCode),
    );
    if (found) {
      return { build: games[i].game.gameBuild, player: found };
    }
  }
  return undefined;
};

/** A player's character icon, as their game's build draws it. */
const FighterIcon = ({
  build,
  player,
  size = 24,
  className,
}: {
  build: string | undefined;
  player: PlayerInfo;
  size?: number;
  className?: string;
}) => {
  const iconOf = useRecordingCharacterIcon(build);
  return (
    <RecordingStockIcon stock={iconOf(player.characterId, player.characterColor)} size={size} className={className} />
  );
};

/** A game as a tile: its stage, framed by who won it (the player's side green, red), both sides' characters. */
const StageTile = ({ game, me, className }: { game: FileResult; me: Me; className?: string }) => {
  const build = game.game.gameBuild;
  const stageIconOf = useStageIcon(gameOfBuild(build) ?? undefined);
  const recordedOn = gameOfRecording(build);
  const stage = game.game.stageId != null ? gameStageInfo(recordedOn.id, game.game.stageId) : undefined;
  const picture = game.game.stageId != null ? stageIconOf(game.game.stageId) : undefined;
  const iconOf = useRecordingCharacterIcon(build);
  const won = iWon(game, me);
  // The player first, then their teammates, then the others by port.
  const sides = sidesOf(game, myPortOf(game, me));
  const players = sides.flat();
  const winners = new Set(sides.filter(sideWon).flatMap((side) => side.map((p) => p.port)));
  return (
    <Tooltip title={stage?.name ?? ""}>
      <div className={clsx(styles.tile, className)} data-won={won == null ? undefined : String(won)}>
        {picture ? <img className={styles.tileStage} src={picture} alt="" draggable={false} /> : null}
        <div className={styles.tileFighters}>
          {players.map((p) => (
            <RecordingStockIcon
              key={p.port}
              stock={iconOf(p.characterId, p.characterColor)}
              // (Four fit the tile's width.)
              size={players.length > 3 ? 11 : players.length > 2 ? 15 : 16}
              className={winners.has(p.port) ? undefined : styles.tileLoser}
              named={false}
            />
          ))}
        </div>
      </div>
    </Tooltip>
  );
};

/** Practice in Training (P+ Training Mode plays it with takeover): Project+'s own replays, not a mod's. */
const isPracticable = (file: FileResult) =>
  gameOfRecording(file.game.gameBuild).name == null && /\.brep$/i.test(file.fullPath);

/** A render's state, as the Render button's tooltip says it (a click cancels it). */
const renderLabelOf = (render: RenderJobInfo | undefined) =>
  render?.state === "queued"
    ? ReplayFileMessages.renderWaiting()
    : render
    ? ReplayFileMessages.renderingToVideo(Math.round((render.progress ?? 0) * 100))
    : ReplayFileMessages.renderToVideo();

/**
 * What a set's games do: open the stats page (its previous and next are the set's games), Play (the set as the
 * playback's << >>), Render (w/ Music / No Music) and the "..." menu (Reveal location, Delete), which a right click on
 * the row opens too, with Play.
 */
function useGameActions(games: FileResult[]) {
  const { replayService, dolphinService } = useServices();
  const { renderHighlights } = useDolphinActions(dolphinService);
  const presenter = useReplayPresenter();
  const { goToReplayStatsPage } = useReplayBrowserNavigation();
  const playInList = useReplayListPlayer();
  const renders = useMatchRenders();
  const queryClient = useQueryClient();
  const { showError, showSuccess } = useToasts();
  const [menu, setMenu] = useState<{ index: number; anchorEl?: HTMLElement } | null>(null);
  // (Still the closed one's while it fades out.)
  const [menuPlace, setMenuPlace] = useState<MenuPlace>();
  const [renderMenu, setRenderMenu] = useState<{ index: number; anchorEl: HTMLElement } | null>(null);
  const paths = games.map((g) => g.fullPath);

  const select = (index: number) => {
    // The stats page's previous and next are the set's games.
    useReplays.setState((state) => {
      state.files = games;
    });
    presenter.selectFile(games[index], index, games.length);
    goToReplayStatsPage(games[index].fullPath);
  };
  const play = (index: number) => void playInList(paths, paths[index]);
  const cancelRender = (render: RenderJobInfo) => void dolphinService.cancelRender(render.jobId);
  const openRender = (index: number, anchorEl: HTMLElement) => {
    const render = renders.get(games[index].fullPath);
    if (render) {
      cancelRender(render);
    } else {
      setRenderMenu({ index, anchorEl });
    }
  };
  const openMenu = (index: number, anchorEl: HTMLElement) => {
    setMenu({ index, anchorEl });
    setMenuPlace(undefined);
  };
  const openRowMenu = (index: number, at: MenuPlace) => {
    setMenu({ index });
    setMenuPlace(at);
  };
  const playFromMenu = () => {
    if (menu) {
      play(menu.index);
    }
    setMenu(null);
  };
  const reveal = () => {
    if (menu) {
      window.launcher.shell.showItemInFolder(games[menu.index].fullPath);
    }
    setMenu(null);
  };
  const remove = () => {
    if (menu) {
      const file = games[menu.index];
      replayService
        .deleteReplays([file.id])
        .then(() => {
          showSuccess(ReplayBrowserMessages.filesDeleted(1));
          void queryClient.invalidateQueries({ queryKey: ["setGames"] });
          void queryClient.invalidateQueries({ queryKey: ["localOnlyGames"] });
          void queryClient.invalidateQueries({ queryKey: ["favoriteGames"] });
          void queryClient.invalidateQueries({ queryKey: ["replayCount"] });
        })
        .catch(showError);
    }
    setMenu(null);
  };
  // Render to video: the whole game, as the Replays list rendered it (Settings > Clips), named as the replay is.
  const renderGame = (index: number, music: boolean) => {
    const file = games[index];
    void renderHighlights({
      items: [{ path: file.fullPath, startFrame: 0, endFrame: 0 }],
      names: [file.fileName.replace(/\.brep$/i, "")],
      music,
      combo: false,
      wholeMatch: true,
    });
  };
  const renderItems = (index: number, close: () => void) => {
    const render = renders.get(games[index].fullPath);
    if (render) {
      return [
        {
          onClick: () => {
            cancelRender(render);
            close();
          },
          icon: <RenderVideoIcon fontSize="small" />,
          label: renderLabelOf(render),
        },
      ];
    }
    return [
      {
        onClick: () => {
          renderGame(index, true);
          close();
        },
        icon: <MusicNoteIcon fontSize="small" />,
        label: ReplayFileMessages.renderWithMusic(),
      },
      {
        onClick: () => {
          renderGame(index, false);
          close();
        },
        icon: <MusicOffIcon fontSize="small" />,
        label: ReplayFileMessages.renderNoMusic(),
      },
    ];
  };

  const menus = (
    <>
      <IconMenu
        anchorEl={menu?.anchorEl}
        anchorReference={menuPlace ? "anchorPosition" : "anchorEl"}
        anchorPosition={menuPlace}
        open={menu != null}
        onClose={() => setMenu(null)}
        onClick={(e) => e.stopPropagation()}
        items={[
          ...(menuPlace
            ? [
                {
                  onClick: playFromMenu,
                  icon: <PlayCircleOutlineIcon fontSize="small" />,
                  label: ReplayFileMessages.launchReplay(),
                },
              ]
            : []),
          { onClick: reveal, icon: <FolderIcon fontSize="small" />, label: FileListMessages.revealLocation() },
          { onClick: remove, icon: <DeleteIcon fontSize="small" />, label: FileListMessages.delete() },
        ]}
      />
      <IconMenu
        anchorEl={renderMenu?.anchorEl}
        open={renderMenu != null}
        onClose={() => setRenderMenu(null)}
        onClick={(e) => e.stopPropagation()}
        items={renderMenu ? renderItems(renderMenu.index, () => setRenderMenu(null)) : []}
      />
    </>
  );
  return { select, play, openMenu, openRowMenu, openRender, cancelRender, renders, menus };
}

/**
 * An opened set's games, one line each: its number, stage, characters (the player's first, the losers greyed),
 * length, the star, Render, the "..." menu and Play. Play keeps the set as the playback's << >>; a click opens the game's stats
 * page, which steps through the set.
 */
const SetGames = ({ games, me }: { games: FileResult[]; me: Me }) => {
  const actions = useGameActions(games);
  return (
    <div className={styles.games} onClick={(e) => e.stopPropagation()}>
      {games.map((file, index) => (
        <SetGame
          key={file.fullPath}
          file={file}
          number={index + 1}
          me={me}
          render={actions.renders.get(file.fullPath)}
          onSelect={() => actions.select(index)}
          onPlay={() => actions.play(index)}
          onRender={(anchorEl) => actions.openRender(index, anchorEl)}
          onMenu={(anchorEl) => actions.openMenu(index, anchorEl)}
          onRowMenu={(at) => actions.openRowMenu(index, at)}
        />
      ))}
      {actions.menus}
    </div>
  );
};

/** A row with buttons of its own that is clicked as one itself: also with the keyboard and in controller mode. */
const rowButton = (onClick: (event: React.MouseEvent<HTMLElement>) => void) => ({
  role: "button",
  tabIndex: 0,
  onClick,
  onKeyDown: (event: React.KeyboardEvent<HTMLElement>) => {
    if (event.key === "Enter" && event.target === event.currentTarget) {
      event.currentTarget.click();
    }
  },
});

/** Where a right click was: its menu opens there. */
type MenuPlace = { left: number; top: number };

/** A game's row with a right-click menu, which controller mode's menu button opens too (lib/controller). */
const rowMenu = (open: (at: MenuPlace) => void) => ({
  "data-row-menu": "",
  onContextMenu: (event: React.MouseEvent<HTMLElement>) => {
    // (A player's hover card and menu are portals, whose clicks React bubbles here.)
    if (event.currentTarget.contains(event.target as Node)) {
      event.preventDefault();
      event.stopPropagation();
      open({ left: event.clientX, top: event.clientY });
    }
  },
});

/** One game of an opened set. */
const SetGame = ({
  file,
  number,
  me,
  render,
  onSelect,
  onPlay,
  onRender,
  onMenu,
  onRowMenu,
}: {
  file: FileResult;
  number: number;
  me: Me;
  render: RenderJobInfo | undefined;
  onSelect: () => void;
  onPlay: () => void;
  onRender: (anchorEl: HTMLElement) => void;
  onMenu: (anchorEl: HTMLElement) => void;
  onRowMenu: (at: MenuPlace) => void;
}) => {
  const game = file.game;
  const stageIconOf = useStageIcon(gameOfBuild(game.gameBuild) ?? undefined);
  const stage = game.stageId != null ? gameStageInfo(gameOfRecording(game.gameBuild).id, game.stageId) : undefined;
  const picture = game.stageId != null ? stageIconOf(game.stageId) : undefined;
  const sides = sidesOf(file, myPortOf(file, me));
  // A team battle's names too: the set's row can't say who played with whom in a game.
  const named = game.isTeams && game.players.length > 2;
  const playing = usePlaylistStore((store) => store.source === REPLAY_LIST && store.current?.path === file.fullPath);
  const practiceInTraining = usePracticeInTraining();
  const practicable = isPracticable(file);
  const renderLabel = renderLabelOf(render);
  const { ref, jumpedTo } = useJumpedTo(file.fullPath);
  return (
    <div
      ref={ref}
      className={clsx(styles.game, playing && styles.gamePlaying, jumpedTo && styles.jumpedTo)}
      {...rowButton(onSelect)}
      {...rowMenu(onRowMenu)}
      data-part="game"
    >
      <span className={styles.gameNumber}>G{number}</span>
      {picture ? <img className={styles.gameStage} src={picture} alt="" draggable={false} /> : <span />}
      <span className={styles.gameStageName}>{stage?.name ?? ReplayFileMessages.unknownStage()}</span>
      <span className={styles.gameFighters}>
        {sides.map((side, i) => (
          <React.Fragment key={side[0].port}>
            {i > 0 && <span className={styles.dim}>vs</span>}
            <span className={styles.gameSide}>
              {side.map((p) => {
                const name = nameOf(p);
                return (
                  <Tooltip key={p.port} title={name}>
                    <span className={styles.gameFighter}>
                      <FighterIcon
                        build={game.gameBuild}
                        player={p}
                        className={
                          sideWon(side) || !game.players.some((q) => q.isWinner) ? undefined : styles.tileLoser
                        }
                      />
                      {named && <span className={styles.playerName}>{name}</span>}
                    </span>
                  </Tooltip>
                );
              })}
            </span>
          </React.Fragment>
        ))}
      </span>
      <span className={clsx(styles.small, styles.gameLength)}>
        {game.lastFrame != null ? convertFrameCountToDurationString(game.lastFrame, "long") : null}
      </span>
      <span className={styles.gameButtons} onClick={(e) => e.stopPropagation()}>
        <FavoriteStar games={[file]} fontSize="small" />
        <Tooltip title={renderLabel}>
          <IconButton size="small" onClick={(e) => onRender(e.currentTarget)}>
            <RenderVideoIcon fontSize="small" />
          </IconButton>
        </Tooltip>
        <Tooltip title={ReplayFileMessages.moreOptions()}>
          <IconButton size="small" onClick={(e) => onMenu(e.currentTarget)}>
            <MoreHorizIcon fontSize="small" />
          </IconButton>
        </Tooltip>
        {practicable && (
          <Tooltip title={ProjectPunchMessages.practice()}>
            <IconButton size="small" onClick={() => void practiceInTraining(file.fullPath)}>
              <LabIcon fontSize="small" />
            </IconButton>
          </Tooltip>
        )}
        <Tooltip title={ReplayFileMessages.launchReplay()}>
          <IconButton size="small" onClick={onPlay}>
            <PlayCircleOutlineIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      </span>
    </div>
  );
};

/** Under the score: the games on this computer that added no win, so 0 - 2 beside 3 games adds up. */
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
  return <div className={styles.noWin}>{text}</div>;
};

/** The player's own rating change under the score. */
const OwnRatingChange = ({ player }: { player?: MatchHistoryPlayer }) => {
  if (!player) {
    return null;
  }
  // (A player still placing has no change shown, as a set that changed no rating.)
  if (player.ratingChange == null) {
    return null;
  }
  return (
    <div className={styles.small} style={{ color: ratingChangeColor(player.ratingChange) }}>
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
      e.stopPropagation();
      window.launcher.shell.openExternal(ruleset.link).catch(() => undefined);
    }}
    className={styles.small}
    style={{ display: "block", color: "var(--text-secondary)" }}
  >
    {ruleset.version > 0 ? `${ruleset.name} v${ruleset.version}` : ruleset.name}
  </a>
);

/** A server set's other player: their character here (if a game is), name and rank, and their rating in Ranked. */
const PlayerCell = ({
  player,
  fighter,
  showPlace = false,
  showWins = false,
}: {
  player: MatchHistoryPlayer;
  fighter?: { build?: string; player: PlayerInfo };
  showPlace?: boolean;
  /** A 2v2 match: the games the player's team won (the teams change every game). */
  showWins?: boolean;
}) => {
  return (
    <div className={styles.player}>
      {fighter && <FighterIcon build={fighter.build} player={fighter.player} />}
      <UserName
        user={{ ...player, displayName: playerName(player) }}
        showBadge={true}
        showCode={false}
        profileLink={player.displayName !== ""}
      />
      {player.ratingBefore != null && <span className={styles.small}>{formatRating(player.ratingBefore)}</span>}
      {showPlace && player.place != null && <span className={styles.place}>{formatPlace(player.place)}</span>}
      {showWins && <span className={styles.small}>{Messages.twosWins(player.wins)}</span>}
    </div>
  );
};
