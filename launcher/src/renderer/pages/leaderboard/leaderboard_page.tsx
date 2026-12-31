import { onlineGame, rankedGameParam } from "@common/online_games";
import { countryName } from "@common/profile";
import CloseIcon from "@mui/icons-material/Close";
import SearchIcon from "@mui/icons-material/Search";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import InputAdornment from "@mui/material/InputAdornment";
import Table from "@mui/material/Table";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import TextField from "@mui/material/TextField";
import Tooltip from "@mui/material/Tooltip";
import Typography from "@mui/material/Typography";
import { useQuery } from "@tanstack/react-query";
import React, { useCallback, useEffect, useMemo, useState } from "react";

import { Flag } from "@/components/flag/flag";
import { InfiniteScrollContainer } from "@/components/infinite_scroll_container/infinite_scroll_container";
import { PagedListStatus } from "@/components/paged_list_status/paged_list_status";
import { CharacterIcon } from "@/components/profile/character_icon";
import { ProfileGameContext } from "@/components/profile/ranked_games";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { SocialMessages } from "@/components/social/social.messages";
import { UserName } from "@/components/user_name/user_name";
import { useHomeGames } from "@/lib/home_games/use_home_games";
import { useAccount } from "@/lib/hooks/use_account";
import { useCursorPages } from "@/lib/hooks/use_cursor_pages";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useRowWindow } from "@/lib/hooks/use_row_window";
import { useSearchText } from "@/lib/hooks/use_search_text";
import { formatRating, formatRecord, RATING_DOWN_COLOR, RATING_UP_COLOR } from "@/lib/ranked_format";
import { MatchHistoryPageMessages as MatchHistoryMessages } from "@/pages/match_history/match_history_page.messages";
import { GameChipPick } from "@/pages/play/game_chips/game_chips_view";
import { useServices } from "@/services";
import type { LeaderboardEntry } from "@/services/backend/types";

import { LeaderboardPageMessages as Messages } from "./leaderboard_page.messages";
import styles from "./leaderboard_page.module.css";
import { PlaceBox } from "./place_box";
import { RankChartHead } from "./rank_chart";
import { useBoard } from "./use_board";

/** How long loaded pages (a search's, the whole board's) are shown again without a request. */
const SEARCH_STALE_MS = 60_000;
/** How long the row the player went to is marked. */
const WENT_TO_MS = 2000;

/**
 * The ranked leaderboard: everyone with a rated set, by Elo rating. Slippi has its leaderboards
 * on slippi.gg rather than in the launcher; this is a plain table in the launcher's style.
 * The list has its whole height from the start, but only the rows near the view are drawn ({@link useRowWindow}) and
 * only the pages the player stops at are loaded ({@link useBoard}); the "#" head takes a place to go to
 * ({@link PlaceBox}). The search box (right of the title) finds players by name or connect code on the server, as the
 * player types: it waits for a pause in the typing and sends at most one search a second ({@link useSearchText}), a
 * search typed again (or the cleared box) within {@link SEARCH_STALE_MS} shows its pages without asking again, and the
 * last list stays (dimmed) until the new one arrives.
 */
export const LeaderboardPage = React.memo(function LeaderboardPage() {
  const { backendService } = useServices();
  const myUid = useAccount((s) => s.user?.uid);
  const myCode = useAccount((s) => s.userData?.playKey?.connectCode);
  // One game's ladder at a time (docs/design/every-game.md §1): Home's chip games that have Ranked, as chips; first
  // the client's game (Home's one ticked game), else Project+'s.
  const { game: clientGame } = useOnlineGame();
  const home = useHomeGames();
  const rankedChips = home.chips.filter((c) => c.caps.ranked);
  const [pickedKey, setPickedKey] = useState<string | null>(null);
  const picked =
    rankedChips.find((c) => c.item.key === pickedKey) ??
    rankedChips.find((c) => c.caps.online?.id === clientGame.id) ??
    rankedChips.find((c) => c.item.pplus);
  const pickedGame = onlineGame(picked?.caps.online?.id ?? clientGame.id);
  const game = rankedGameParam(pickedGame.id);
  const gameName = pickedGame.name;
  const [text, setText] = useState("");
  const search = useSearchText(text);
  // All, or the player and their friends (docs/design/launcher-redesign.md §7).
  const [scope, setScope] = useState<"all" | "friends">("all");
  const friendsBoard = useQuery({
    queryKey: ["friendsLeaderboard", myUid, game],
    queryFn: () => backendService.fetchFriendsLeaderboard(game),
    enabled: scope === "friends" && myUid != null,
  });
  // The player's own row, pinned under the list: their code searched (positions are the whole board's).
  const myRow = useQuery({
    queryKey: ["leaderboardMe", myCode, game],
    queryFn: async () => {
      const page = await backendService.fetchLeaderboard(undefined, myCode, game);
      return page.entries.find((e) => e.uid === myUid) ?? null;
    },
    enabled: myCode != null && myUid != null,
    staleTime: SEARCH_STALE_MS,
  });

  const fetchPage = useCallback(
    async (after: string | undefined) => {
      const page = await backendService.fetchLeaderboard(after, search || undefined, game);
      return { items: page.entries, next: page.next };
    },
    [backendService, search, game],
  );
  const pages = useCursorPages<LeaderboardEntry>({
    queryKey: ["leaderboard", search, game],
    fetchPage,
    enabled: search !== "",
    keepPrevious: true,
    staleTime: SEARCH_STALE_MS,
  });
  // The search whose matches are listed, "" for the whole board: it stays until the first search's matches are here.
  const [listed, setListed] = useState("");
  const listedNow = search === "" || (!pages.isLoading && !pages.isPrevious) ? search : listed;
  if (listedNow !== listed) {
    setListed(listedNow);
  }
  const list = scope === "friends" ? "friends" : listedNow === "" ? "board" : "search";
  const needle = search.toLowerCase();
  const friendsRows = useMemo(
    () =>
      (friendsBoard.data?.entries ?? []).filter(
        (e) => !needle || e.displayName.toLowerCase().includes(needle) || e.connectCode.toLowerCase().includes(needle),
      ),
    [friendsBoard.data, needle],
  );
  const matches = list === "friends" ? friendsRows : pages.items;

  // Only the rows near the view are drawn: all of a deep scroll's rows stayed on the page, thousands of them, and the
  // whole launcher slowed down with them (bug report #1188).
  const { ref: tableRef, from, to, stuck, rowHeight, update: updateWindow, scrollToRow } = useRowWindow();
  const board = useBoard({ game, from, to, active: list === "board", staleTime: SEARCH_STALE_MS });
  const count = list === "board" ? board.total ?? 0 : matches.length;
  // The player's own row is always drawn, at its place among the rows left out too: it is sticky (Sarah's board), under
  // the column heads when the list is scrolled below it, at the list's foot when it is still below, in its place while
  // that is on screen, so it slides in and out of the list at either edge. Stuck, a line splits it from the rows.
  const me = myRow.data;
  let mine: { index: number; entry: LeaderboardEntry } | null = null;
  if (list === "board") {
    const entry = board.loaded.find((e) => e.uid === myUid) ?? me;
    mine = entry && entry.position <= count ? { index: entry.position - 1, entry } : null;
  } else {
    const index = matches.findIndex((e) => e.uid === myUid);
    mine = index < 0 ? null : { index, entry: matches[index] };
  }
  const myIndex = mine?.index;
  useEffect(() => updateWindow(count, myIndex), [updateWindow, count, myIndex]);

  // The row the "#" box went to, marked for a moment.
  const [wentTo, setWentTo] = useState<number | null>(null);
  useEffect(() => {
    if (wentTo == null) {
      return;
    }
    const timer = setTimeout(() => setWentTo(null), WENT_TO_MS);
    return () => clearTimeout(timer);
  }, [wentTo]);
  const goToPlace = useCallback(
    (place: number) => {
      const index = Math.min(Math.max(place, 1), count) - 1;
      if (index >= 0) {
        scrollToRow(index);
        setWentTo(index);
      }
    },
    [count, scrollToRow],
  );

  const drawn: React.ReactNode[] = [];
  let next = 0;
  const draw = (index: number) => {
    if (index > next) {
      drawn.push(<SpacerRow key={`space-${drawn.length}`} rows={index - next} rowHeight={rowHeight} />);
    }
    next = index + 1;
    const entry = index === myIndex ? mine?.entry : list === "board" ? board.entryAt(index) : matches[index];
    drawn.push(
      entry ? (
        <LeaderboardRow
          key={index === myIndex ? "me" : `${index}-${entry.uid}`}
          entry={entry}
          isMe={index === myIndex}
          stuck={index === myIndex ? stuck : undefined}
          marked={index === wentTo}
        />
      ) : (
        <LoadingRow key={index} position={index + 1} />
      ),
    );
  };
  const last = Math.min(to, count);
  if (myIndex != null && myIndex < from) {
    draw(myIndex);
  }
  for (let i = from; i < last; i++) {
    draw(i);
  }
  if (myIndex != null && myIndex >= Math.max(last, from)) {
    draw(myIndex);
  }
  if (next < count) {
    drawn.push(<SpacerRow key="space-end" rows={count - next} rowHeight={rowHeight} />);
  }
  const dimmed =
    list !== "friends" && (search !== listedNow || (list === "board" ? board.isPrevious : pages.isPrevious));
  const { total } = board;

  return (
    // Its names' hover cards and profiles show this game's rank (docs/design/profiles.md §11), not the player's pick.
    <ProfileGameContext.Provider value={game ?? ""}>
      <div className={styles.page}>
        <div className={styles.head}>
          <div className={styles.titleBlock}>
            <h1 className={styles.title}>{Messages.leaderboard()}</h1>
            {/* A mod's leaderboard says whose under the title ("Cobalt 1.34 · 11 ranked players"): beside it, the
                name ran into the All / Friends switch. */}
            {(game != null || total != null) && (
              <div className={styles.count} data-testid="leaderboard-subtitle">
                {game != null && <span className={styles.titleGame}>{gameName}</span>}
                {game != null && total != null && " · "}
                {total != null && Messages.rankedPlayers(total)}
              </div>
            )}
          </div>
          {myUid && (
            <div className={styles.seg} role="tablist">
              {(["all", "friends"] as const).map((v) => (
                <button
                  key={v}
                  type="button"
                  role="tab"
                  aria-selected={scope === v}
                  className={scope === v ? styles.segOn : undefined}
                  onClick={() => setScope(v)}
                  data-testid={`leaderboard-${v}`}
                >
                  {v === "all" ? MatchHistoryMessages.all() : SocialMessages.friends()}
                </button>
              ))}
            </div>
          )}
          <TextField
            size="small"
            hiddenLabel={true}
            value={text}
            placeholder={Messages.searchPlaceholder()}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && text !== "") {
                e.stopPropagation();
                setText("");
              }
            }}
            inputProps={{
              "aria-label": Messages.searchPlaceholder(),
              "data-testid": "leaderboard-search",
              maxLength: 64,
            }}
            InputProps={{
              startAdornment: (
                <InputAdornment position="start">
                  <SearchIcon fontSize="small" />
                </InputAdornment>
              ),
              endAdornment: (
                <InputAdornment position="end" sx={{ width: 28, justifyContent: "center" }}>
                  {search !== "" && (pages.isPrevious || pages.isLoading) ? (
                    <CircularProgress color="inherit" size={14} />
                  ) : text !== "" ? (
                    <IconButton size="small" aria-label={Messages.clearSearch()} onClick={() => setText("")}>
                      <CloseIcon fontSize="inherit" />
                    </IconButton>
                  ) : null}
                </InputAdornment>
              ),
            }}
            className={styles.search}
          />
        </div>
        {rankedChips.length > 1 && picked && (
          <GameChipPick
            chips={rankedChips}
            picked={picked.item.key}
            coversUrl={home.library.coversUrl}
            onPick={setPickedKey}
          />
        )}
        <div className={styles.list}>
          <InfiniteScrollContainer
            onLoadMore={pages.loadMore}
            hasMore={list === "search" && pages.hasMore && !pages.error}
            isLoading={list === "search" && (pages.isLoading || pages.isLoadingMore)}
            resetKey={`${list}:${listedNow}:${game}`}
          >
            {count === 0 && (list === "board" ? board.error : list === "search" && pages.error) ? null : (
              <Table
                ref={tableRef}
                size="small"
                stickyHeader={true}
                style={{ opacity: dimmed ? 0.5 : 1, transition: "opacity 150ms" }}
              >
                <LeaderboardColumns />
                <LeaderboardHead game={game} onPlace={list === "board" && count > 0 ? goToPlace : undefined} />
                <TableBody>{drawn}</TableBody>
              </Table>
            )}
            {count === 0 &&
              (list === "board" ? total === 0 : list === "search" && !pages.isLoading && !pages.error) && (
                <Typography variant="body2" color="text.secondary" sx={{ padding: 2 }}>
                  {list === "search" ? Messages.noMatches(listedNow) : Messages.empty()}
                </Typography>
              )}
            {list === "search" && <PagedListStatus pages={pages} />}
            {list === "board" && count === 0 && <PagedListStatus pages={board} />}
          </InfiniteScrollContainer>
        </div>
        {/* Rows still to load say so themselves; a wait or an error is said under the list, wherever it is scrolled to. */}
        {list === "board" && count > 0 && (board.error || board.rateLimitedFor != null) && (
          <PagedListStatus pages={board} />
        )}
      </div>
    </ProfileGameContext.Provider>
  );
});

/**
 * The columns' widths. The table's layout is fixed (the CSS): sized
 * from its rows, the columns moved left and right as pages of other names and numbers loaded in while scrolling
 * (Sarah's board). Each width holds its widest content (padding included): the position with a change beside it
 * ("1234 ▼-123"), the badge, the main, "9999.9", "999-999"; the player's column takes the rest. The widths are the
 * CSS's, which has smaller ones for a narrow page: at the wide ones, a Steam Deck's page left the player none.
 */
export const LeaderboardColumns = React.memo(function LeaderboardColumns() {
  return (
    <colgroup>
      <col className={styles.positionCol} />
      <col className={styles.rankCol} />
      <col />
      <col className={styles.mainCol} />
      <col className={styles.ratingCol} />
      <col className={styles.recordCol} />
    </colgroup>
  );
});

export const LeaderboardHead = React.memo(function LeaderboardHead({
  game,
  onPlace,
}: {
  game?: string;
  /** Goes to a place on the board: the "#" is then a box to type it in. */
  onPlace?: (place: number) => void;
}) {
  return (
    <TableHead>
      <TableRow>
        <TableCell>
          {onPlace ? <PlaceBox onPlace={onPlace} /> : <span className={styles.position}>{Messages.position()}</span>}
        </TableCell>
        <TableCell align="center" sx={{ whiteSpace: "nowrap" }}>
          {/* The word, and a "?" for the cutoffs and how rare each tier is (Sarah's board). */}
          <RankChartHead label={Messages.rank()} game={game} />
        </TableCell>
        <TableCell>{Messages.player()}</TableCell>
        <TableCell>{Messages.main()}</TableCell>
        <TableCell align="right">{Messages.rating()}</TableCell>
        <TableCell align="right" sx={{ whiteSpace: "nowrap" }}>
          {Messages.record()}
        </TableCell>
      </TableRow>
    </TableHead>
  );
});

export const LeaderboardRow = React.memo(function LeaderboardRow({
  entry,
  isMe,
  stuck,
  marked,
}: {
  entry: LeaderboardEntry;
  isMe: boolean;
  /** The player's own row in the list, stuck to the list's top or foot (see LeaderboardPage). */
  stuck?: "top" | "bottom" | null;
  /** Just gone to from the "#" box. */
  marked?: boolean;
}) {
  const strong = isMe ? { fontWeight: "bold" } : undefined;
  return (
    <TableRow
      data-row={true}
      data-me={isMe || undefined}
      data-stuck={stuck ?? undefined}
      data-marked={marked || undefined}
      className={isMe ? styles.meRow : undefined}
    >
      <TableCell sx={{ whiteSpace: "nowrap", ...strong }}>
        <span className={styles.position}>{entry.position}</span>
        <PositionChange change={entry.positionChange} />
      </TableCell>
      <TableCell align="center" sx={{ paddingY: "4px" }}>
        <RankBadge rank={entry.rank} setsToPlace={entry.setsToPlace} size="small" />
      </TableCell>
      <TableCell className={styles.playerCell} sx={strong}>
        {/* The flag, the name and the code in one cell (docs/design/launcher-redesign.md §7). In a narrow window the
            code gives way first, all of it, and the name is cut only when it alone is wider than the column
            (UserName's code). */}
        <span className={styles.player}>
          {entry.country && <Flag code={entry.country} height={13} title={countryName(entry.country)} />}
          <UserName user={entry} profileLink={true} badgePlace="leaderboard" classes={{ code: styles.code }} />
        </span>
      </TableCell>
      <TableCell sx={{ paddingY: "2px" }}>
        {(entry.main || entry.mainIcon) && (
          <CharacterIcon character={entry.main ?? ""} icon={entry.mainIcon} iconLabel={entry.mainIconLabel} size={24} />
        )}
      </TableCell>
      <TableCell align="right" sx={{ whiteSpace: "nowrap", ...strong }}>
        {formatRating(entry.rating)}
      </TableCell>
      <TableCell align="right" sx={{ whiteSpace: "nowrap", ...strong }}>
        {formatRecord(entry.wins, entry.losses)}
      </TableCell>
    </TableRow>
  );
});

/** The room of `rows` rows that are not drawn. */
const SpacerRow = ({ rows, rowHeight }: { rows: number; rowHeight: number }) => (
  <tr aria-hidden={true} data-spacer={rows}>
    <td colSpan={6} style={{ height: rows * rowHeight, padding: 0, border: 0 }} />
  </tr>
);

/** A row whose page is not loaded yet: its place, and a bar where the name will be. */
const LoadingRow = React.memo(function LoadingRow({ position }: { position: number }) {
  return (
    <TableRow data-row={true} data-loading={true}>
      <TableCell sx={{ whiteSpace: "nowrap" }}>
        <span className={styles.position}>{position}</span>
      </TableCell>
      <TableCell />
      <TableCell>
        <span className={styles.loadingName} />
      </TableCell>
      <TableCell />
      <TableCell />
      <TableCell />
    </TableRow>
  );
});

/**
 * How far a player moved in the last 24 hours, small beside the position: a green triangle up and
 * the places, a red one down and `-places`, `NEW` for a player who placed since; nothing when
 * the player did not move (or from an older server).
 */
export const PositionChange = React.memo(function PositionChange({ change }: { change?: number | null }) {
  if (change === null) {
    return (
      <Tooltip title={Messages.newEntryTooltip()}>
        <span
          data-testid="position-change"
          className={styles.change}
          style={{ color: RATING_UP_COLOR, fontSize: 9, letterSpacing: 0.5 }}
        >
          {Messages.newEntry().toUpperCase()}
        </span>
      </Tooltip>
    );
  }
  if (change === undefined || change === 0) {
    return null;
  }
  const up = change > 0;
  return (
    <Tooltip title={up ? Messages.movedUp(change) : Messages.movedDown(-change)}>
      <span
        data-testid="position-change"
        className={styles.change}
        style={{ color: up ? RATING_UP_COLOR : RATING_DOWN_COLOR }}
      >
        <svg width={7} height={6} viewBox="0 0 7 6" aria-hidden={true}>
          <path d={up ? "M3.5 0L7 6H0z" : "M0 0h7L3.5 6z"} fill="currentColor" />
        </svg>
        {up ? change : `-${-change}`}
      </span>
    </Tooltip>
  );
});
