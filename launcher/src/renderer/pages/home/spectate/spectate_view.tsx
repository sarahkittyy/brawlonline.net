import type { TwitchStream } from "@accounts/types";
import { buildName, ONLINE_GAMES, onlineGame, PPLUS_ONLINE_GAME } from "@common/online_games";
import { countryName } from "@common/profile";
import ChevronRightIcon from "@mui/icons-material/ChevronRight";
import CloseIcon from "@mui/icons-material/Close";
import CloudOffOutlinedIcon from "@mui/icons-material/CloudOffOutlined";
import ExpandMoreIcon from "@mui/icons-material/ExpandMore";
import GridViewOutlinedIcon from "@mui/icons-material/GridViewOutlined";
import LandscapeOutlinedIcon from "@mui/icons-material/LandscapeOutlined";
import LiveTvOutlinedIcon from "@mui/icons-material/LiveTvOutlined";
import LockOutlinedIcon from "@mui/icons-material/LockOutlined";
import RefreshIcon from "@mui/icons-material/Refresh";
import SearchIcon from "@mui/icons-material/Search";
import SearchOffOutlinedIcon from "@mui/icons-material/SearchOffOutlined";
import VisibilityOutlinedIcon from "@mui/icons-material/VisibilityOutlined";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import FormControlLabel from "@mui/material/FormControlLabel";
import IconButton from "@mui/material/IconButton";
import InputAdornment from "@mui/material/InputAdornment";
import InputBase from "@mui/material/InputBase";
import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { LiveGameEntry, LiveMode, LivePlayer, SpectateState } from "@spectate/types";
import { liveGameOf } from "@spectate/types";
import { clsx } from "clsx";
import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { ShellMessages } from "@/app/shell/shell.messages";
import { CharacterNameTooltip } from "@/components/character_name_tooltip";
import { Flag } from "@/components/flag/flag";
import { MiniProfileTooltip } from "@/components/profile/mini_profile";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { OWN_TOOLTIP, RowTooltip } from "@/components/row_tooltip";
import { TwitchGlyph, TwitchStreamCard } from "@/components/twitch/twitch";
import { TwitchMessages } from "@/components/twitch/twitch.messages";
import { useRowsShown } from "@/lib/hooks/use_rows_shown";
import { usePlayerMenuOpener } from "@/lib/social/use_player_menu";
import { useMultiviewDragContext } from "@/lib/spectate/use_multiview";
import { useNow } from "@/lib/spectate/use_spectate";
import { useOpenTournament } from "@/lib/tournaments/open_tournament";
import { openTwitch } from "@/lib/twitch/use_twitch";
import { getGameCharacterIcon, getGameCharacterName, useEnsureGameCharacterIcons } from "@/lib/utils";
import chipStyles from "@/pages/play/game_chips/game_chips.module.css";
import { useStageIcon } from "@/pages/rulesets/stages_section";
import { DEFAULT_THEME_COLOR } from "@/styles/theme_color";

import { KeepRowsInView } from "./keep_rows_in_view";
import { MODE_KINDS, ModeFilter, modeLabel } from "./mode_filter";
import { SpectateMessages as Messages } from "./spectate.messages";
import styles from "./spectate.module.css";

export type SpectateListState =
  | { kind: "logged-out" }
  | { kind: "loading" }
  | { kind: "unreachable" }
  | { kind: "ready"; games: LiveGameEntry[] };

/** The list's order: by the game clock (newest first), or by the players' Elo (highest first). */
export type LiveSort = "newest" | "elo";

export type SpectateViewProps = {
  state: SpectateListState;
  /** The player's uid: their own games can't be watched. */
  uid?: string;
  /** What the launcher is watching. */
  watching?: Pick<SpectateState, "status" | "stream" | "waitingForGame">;
  /** The stream whose watch is starting (its row shows a spinner). */
  startingId?: string;
  autoPlay: boolean;
  onAutoPlayChange: (on: boolean) => void;
  /** The games the games filter has picked as it opens (none, the default: every game). The Spectate page passes the
   * ones it last had, so the filter stays as the player left it. */
  initialPickedGames?: readonly string[];
  /** The modes the mode filter has picked as it opens, likewise. */
  initialPickedModes?: readonly LiveMode[];
  /** What the two filters picked, as they open and each time one changes: Auto play picks only from it. */
  onPickedChange?: (games: readonly string[], modes: readonly LiveMode[]) => void;
  onWatch: (game: LiveGameEntry) => void;
  onRetry: () => void;
  onLogIn: () => void;
  /**
   * The time now (ms): each row's game time is counted from its start. Without it the clocks tick by themselves
   * (LiveClock), and a tick redraws only them, not the page.
   */
  now?: number;
  /** Games that appeared since the tab opened: they slide in and pulse once. */
  freshIds?: ReadonlySet<string>;
  sort?: LiveSort;
  onSortChange?: (sort: LiveSort) => void;
  /** The highest-rated game above the list, out of it (the Spectate page; off in tests of the list). */
  showFeatured?: boolean;
  /** Players live on Twitch while they play, most viewers first (docs/design/twitch-live.md): the Twitch row's cards
   * on top and the logo beside their names. */
  streams?: readonly TwitchStream[];
  /** At the Twitch row's right: Connect account, for a player who hasn't connected theirs. With it the row shows
   * without streams too, its heading only (so Connect account is there even when no one streams). */
  twitchAction?: React.ReactNode;
  /** The Twitch row collapsed by the arrow left of its logo: only its heading shows. */
  twitchCollapsed?: boolean;
  onTwitchCollapsedChange?: (collapsed: boolean) => void;
  /**
   * A game's picture (mm's id, PPLUS_ONLINE_GAME for Project+) at a size: the list's game filter, and (`round`, in a
   * circle) the stock of a mod's character that P+ has no icon for. None in tests of the list: the filter shows the
   * games' initials.
   */
  gameArt?: (game: string, size: number, round?: boolean) => React.ReactNode;
  /** Multiview's window (docs/design/multiview.md) is open: its button looks pressed, and rows drag onto it. */
  multiviewOpen?: boolean;
  /** Opens Multiview's window (none: no button). */
  onOpenMultiview?: () => void;
};

/** The games' pictures (SpectateViewProps.gameArt), for the rows without a prop each (LiveGameRow is memo). */
const GameArtContext = React.createContext<SpectateViewProps["gameArt"]>(undefined);

/** A game's colour: Home's chips' fill, the launcher's own for Project+ (and a game the launcher doesn't know). */
const liveGameColor = (id: string): string | undefined =>
  id === PPLUS_ONLINE_GAME ? DEFAULT_THEME_COLOR : ONLINE_GAMES.find((g) => g.id === id)?.themeColor;

/** A game's name for the filter's tooltips: "Project+", "REX 0.5". */
const liveGameName = (id: string): string => (id === PPLUS_ONLINE_GAME ? "Project+" : buildName(id) ?? id);

/**
 * The games of the live games and the games filter's picked ones (a picked game stays in it after its last live game
 * ends, so it can be unpicked), each once, in the games table's order (Project+ first), unknown ones last.
 */
export function liveGamesOf(games: readonly LiveGameEntry[], picked: readonly string[] = []): string[] {
  const ids = new Set([...games.map(liveGameOf), ...picked]);
  const order = ONLINE_GAMES.map((g) => g.id);
  const rank = (id: string) => (order.includes(id) ? order.indexOf(id) : order.length);
  return [...ids].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

/** The games filter after a click on `game`'s icon: picked, or unpicked when it was. None picked shows every game. */
export function pickedAfter(picked: readonly string[], game: string): string[] {
  return picked.includes(game) ? picked.filter((id) => id !== game) : [...picked, game];
}

/** Whether a live game is one of the picked games' and modes' (none picked: every one's). */
const isPicked = (game: LiveGameEntry, games: readonly string[], modes: readonly LiveMode[]): boolean =>
  (games.length === 0 || games.includes(liveGameOf(game))) && (modes.length === 0 || modes.includes(game.mode));

/**
 * The stored picked games, or none (every game) when what's stored isn't a list. A mod's release the games table has
 * since retired is the game's release now (Cobalt 1.35 picked, 1.35.2 live), and a game the table no longer has is
 * left out: its icon would have no picture and its filter would never list a game.
 */
export function pickedGamesOf(stored: unknown): string[] {
  const ids = Array.isArray(stored) ? stored.filter((g): g is string => typeof g === "string") : [];
  const now = ids
    .filter((id) => buildName(id) !== null)
    .map((id) => {
      const listed = onlineGame(id).id;
      return listed === PPLUS_ONLINE_GAME ? id : listed;
    });
  return [...new Set(now)];
}

/** The stored picked modes, or none (every mode) when what's stored isn't a list of them. */
export function pickedModesOf(stored: unknown): LiveMode[] {
  return Array.isArray(stored) ? MODE_KINDS.filter((mode) => stored.includes(mode)) : [];
}

/**
 * The time now (ms), for the games' clocks only: the rows don't take it, so a second's tick redraws the clocks and
 * not every row with its tooltips (the list scrolled sluggishly: with ~100 live games each tick re-rendered all of
 * them, a 40-70 ms frame every second while scrolling).
 */
const NowContext = React.createContext(0);

/** "4:05" since `startedAt`, ticking with the page's clock. */
const GameClock = ({ startedAt }: { startedAt: string }) => <>{gameClock(startedAt, React.useContext(NowContext))}</>;

/**
 * The clocks' time, ticking each second (useNow, stopped while the launcher is quiet) under a page that is given none:
 * a tick re-renders this and the clocks only. The page used to tick itself, drawing its header, filter, search and
 * featured game again every second.
 */
const LiveClock = ({ children }: { children: React.ReactNode }) => (
  <NowContext.Provider value={useNow(1000)}>{children}</NowContext.Provider>
);

/** The clocks' time: `now` when the page is given it, else LiveClock's. */
const ClockProvider = ({ now, children }: { now?: number; children: React.ReactNode }) =>
  now === undefined ? (
    <LiveClock>{children}</LiveClock>
  ) : (
    <NowContext.Provider value={now}>{children}</NowContext.Provider>
  );

const NO_STREAMS: ReadonlyMap<string, TwitchStream> = new Map();
/** The live streams by player uid, for the names in the list and the featured game. */
const StreamsContext = React.createContext<ReadonlyMap<string, TwitchStream>>(NO_STREAMS);

/**
 * By how long the game being played has been going, as each row's clock shows it, newest first (the user,
 * 2026-10-15: sorting by the set's start left the clocks out of order). Games between a set's games come after
 * the games being played, and ended streams at the bottom (they can still be watched from the server for a while).
 */
export function sortLiveGames(games: readonly LiveGameEntry[], sort: LiveSort = "newest"): LiveGameEntry[] {
  const group = (g: LiveGameEntry) => (g.game.state === "playing" ? 0 : g.game.state === "between" ? 1 : 2);
  const newest = (a: LiveGameEntry, b: LiveGameEntry) =>
    group(a) - group(b) || Date.parse(b.game.startedAt) - Date.parse(a.game.startedAt);
  if (sort === "newest") {
    return [...games].sort(newest);
  }
  // By Elo (the user, 2026-10-24): the highest first, games without a placed player after them, ties as above. Ended
  // streams stay at the bottom; a set between its games is still the same set, so it keeps its place.
  const ended = (g: LiveGameEntry) => (g.game.state === "over" ? 1 : 0);
  const elo = (g: LiveGameEntry) => gameElo(g) ?? -Infinity;
  return [...games].sort((a, b) => ended(a) - ended(b) || elo(b) - elo(a) || newest(a, b));
}

/** A game's Elo: the average rating of its placed players (a player still placing has none), or null without one. */
export function gameElo(game: LiveGameEntry): number | null {
  const ratings = game.players.map((p) => p.rating).filter((r): r is number => typeof r === "number");
  return ratings.length > 0 ? ratings.reduce((a, b) => a + b, 0) / ratings.length : null;
}

/** The games with a player whose name or connect code has `search` in it (any case); all of them without one. */
export function searchLiveGames(games: readonly LiveGameEntry[], search: string): readonly LiveGameEntry[] {
  const query = search.trim().toLowerCase();
  if (!query) {
    return games;
  }
  return games.filter((g) =>
    g.players.some((p) => p.displayName.toLowerCase().includes(query) || p.connectCode.toLowerCase().includes(query)),
  );
}

/** "4:05": how long the current game has been going. */
export function gameClock(startedAt: string, now: number): string {
  const secs = Math.max(0, Math.floor((now - Date.parse(startedAt)) / 1000));
  return `${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, "0")}`;
}

/** The set's score ("1-0"), or null before a game was won. Teams: per team. */
export function setScore(game: LiveGameEntry): string | null {
  const sides = sidesOf(game);
  const wins = sides.map((side) => Math.max(...side.map((p) => p.wins)));
  return wins.some((w) => w > 0) ? wins.join("-") : null;
}

/** The players by side: a team per side in a team game, else one player each. */
function sidesOf(game: LiveGameEntry): LivePlayer[][] {
  if (!game.isTeams) {
    return game.players.map((p) => [p]);
  }
  const teams = new Map<number | null, LivePlayer[]>();
  for (const p of game.players) {
    const t = teams.get(p.teamId) ?? [];
    t.push(p);
    teams.set(p.teamId, t);
  }
  return [...teams.values()];
}

/**
 * The game's mode, after its game's name for a mod's game (docs/design/every-game.md): "Cobalt 1.34 · Unranked". A
 * tournament's set has the tournament's name in the mode's place, which opens the set in its bracket.
 */
const ModeLine = ({ game }: { game: LiveGameEntry }) => {
  const build = game.build && (buildName(game.build) ?? game.build);
  return (
    <>
      {build && `${build} · `}
      {game.tournament ? <TournamentName of={game.tournament} /> : modeLabel(game.mode)}
    </>
  );
};

/** (Not a button: the list's rows are one.) */
const TournamentName = ({ of }: { of: NonNullable<LiveGameEntry["tournament"]> }) => {
  const openTournament = useOpenTournament();
  const open = (e: React.SyntheticEvent) => {
    e.preventDefault();
    e.stopPropagation();
    void openTournament(of.code, { event: of.event, set: of.set });
  };
  return (
    <span
      role="link"
      tabIndex={0}
      className={styles.tournamentName}
      data-testid="live-tournament"
      onClick={open}
      onKeyDown={(e) => e.key === "Enter" && open(e)}
    >
      {of.name}
    </span>
  );
};

/**
 * Home > Spectate (docs/design/spectating.md §6.1): every live game, newest first (or by Elo), with who plays, how long
 * the game has been going and how many watch it. A click watches it in the playback Dolphin (switching what it plays).
 * The search above the list keeps the games with a player whose name or code has it.
 */
export const SpectateView = ({
  state,
  uid,
  watching,
  startingId,
  autoPlay,
  onAutoPlayChange,
  initialPickedGames,
  initialPickedModes,
  onPickedChange,
  onWatch,
  onRetry,
  onLogIn,
  now,
  freshIds,
  sort = "newest",
  onSortChange,
  showFeatured = false,
  streams = [],
  twitchAction,
  twitchCollapsed = false,
  onTwitchCollapsedChange,
  gameArt,
  multiviewOpen = false,
  onOpenMultiview,
}: SpectateViewProps) => {
  const status = watchingStatus(watching);
  const streamOf = useMemo(() => new Map(streams.map((s) => [s.uid, s])), [streams]);
  const [search, setSearch] = useState("");
  // The games the filter picked (its icons right of the heading): none picked lists every game's live games; picking
  // games lists only theirs. It opens with initialPickedGames: the Spectate page remembers the filter on this computer
  // as Play's game chips are (PR #95), where the search is still for this visit only.
  const [pickedGames, setPickedGames] = useState<readonly string[]>(() => initialPickedGames ?? []);
  // The modes the filter left of the search picked, the same way (bug report #1169).
  const [pickedModes, setPickedModes] = useState<readonly LiveMode[]>(() => initialPickedModes ?? []);
  const filtering = pickedGames.length > 0 || pickedModes.length > 0;
  const resetFilters = () => {
    setPickedGames([]);
    setPickedModes([]);
  };
  // Auto play picks from the same games: the picked ones, also once none of theirs is live (the list is then empty),
  // so it waits for a picked game's live game.
  useEffect(() => {
    onPickedChange?.(pickedGames, pickedModes);
  }, [pickedGames, pickedModes, onPickedChange]);
  const filterGames = useMemo(
    () => (state.kind === "ready" ? liveGamesOf(state.games, pickedGames) : []),
    [state, pickedGames],
  );
  // The search filters the list only: the featured game and the Twitch row stay as they are (Sarah's board).
  const featured = useMemo(
    () => (showFeatured && state.kind === "ready" ? pickFeatured(state.games, uid) : null),
    [showFeatured, state, uid],
  );
  // The list's games: the featured game is out of the list, but a search lists every game it matches, the featured
  // one too.
  const searching = search.trim() !== "";
  const featuredId = featured?.id;
  const listed = useMemo(() => {
    if (state.kind !== "ready") {
      return [];
    }
    const shown = searchLiveGames(state.games, search).filter(
      (g) => (searching || g.id !== featuredId) && isPicked(g, pickedGames, pickedModes),
    );
    return sortLiveGames(shown, sort);
  }, [state, search, searching, featuredId, pickedGames, pickedModes, sort]);
  const rows = useRowsShown(listed.length);
  const listRef = useRef<HTMLUListElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const watchedId = watching && watching.status !== "idle" && watching.status !== "error" ? watching.stream : null;
  // With the Twitch row's cards showing, the featured game is a card beside them, one band for both (so the live
  // games below keep their room); else the wide box under the row's heading.
  const twitchCards = streams.length > 0 && !twitchCollapsed;
  const twitchRow = (streams.length > 0 || twitchAction) && renderTwitchRow();
  const featuredGame = featured && (
    <FeaturedGame
      game={featured}
      watching={watchedId === featured.id}
      starting={startingId === featured.id}
      busy={startingId != null}
      onWatch={onWatch}
      card={twitchCards}
    />
  );
  return (
    <ClockProvider now={now}>
      <GameArtContext.Provider value={gameArt}>
        <StreamsContext.Provider value={streamOf}>
          <KeepRowsInView
            listRef={listRef}
            barRef={barRef}
            listKey={`${sort}|${search}|${pickedGames.join(",")}|${pickedModes.join(",")}`}
          />
          <div className={styles.block}>
            <div className={styles.head}>
              <h1 className={styles.title}>{ShellMessages.spectate()}</h1>
              {status && <div className={styles.watchStatus}>{status}</div>}
              <span className={styles.grow} />
              {state.kind !== "logged-out" && onOpenMultiview && (
                <Tooltip title={Messages.multiviewTooltip()} placement="top" enterDelay={400} disableInteractive={true}>
                  <Button
                    size="small"
                    color="secondary"
                    variant={multiviewOpen ? "contained" : "outlined"}
                    startIcon={<GridViewOutlinedIcon />}
                    onClick={onOpenMultiview}
                    data-testid="open-multiview"
                  >
                    {Messages.multiview()}
                  </Button>
                </Tooltip>
              )}
              {state.kind !== "logged-out" && (
                <Tooltip title={Messages.autoPlayTooltip()} placement="top" enterDelay={400} disableInteractive={true}>
                  <FormControlLabel
                    className={styles.autoPlay}
                    sx={{ "& .MuiFormControlLabel-label": { fontSize: 13 } }}
                    control={
                      <Switch
                        size="small"
                        color="secondary"
                        checked={autoPlay}
                        onChange={(e) => onAutoPlayChange(e.target.checked)}
                        inputProps={{ "aria-label": Messages.autoPlay() }}
                        data-testid="auto-play"
                      />
                    }
                    label={Messages.autoPlay()}
                  />
                </Tooltip>
              )}
            </div>
            {twitchCards ? (
              <div className={styles.strip}>
                {featuredGame}
                {twitchRow}
              </div>
            ) : (
              <>
                {twitchRow}
                {featuredGame}
              </>
            )}
            {/* The list's own bar, under the Twitch row and the featured game, with its search and sort; it stays at the
            top while the page scrolls, so the list gets the page. */}
            <div ref={barRef} className={styles.bar}>
              <h2 className={styles.barHeading}>{Messages.liveGames()}</h2>
              {filterGames.length > 1 && renderGameFilter()}
              {state.kind === "ready" && <div className={styles.barControls}>{renderListControls()}</div>}
            </div>
            <div className={styles.body}>{renderBody()}</div>
          </div>
        </StreamsContext.Provider>
      </GameArtContext.Provider>
    </ClockProvider>
  );

  function renderTwitchRow() {
    return (
      <section className={styles.twitch} data-testid="twitch-row">
        <div
          className={clsx(styles.twitchHead, (twitchCollapsed || streams.length === 0) && styles.twitchHeadCollapsed)}
        >
          <Tooltip
            title={twitchCollapsed ? ShellMessages.openSidebar() : ShellMessages.foldSidebar()}
            enterDelay={400}
            disableInteractive={true}
          >
            <IconButton
              size="small"
              // The arrow lines up with the page's left edge (in sx: MUI's own margin and colour win over a class).
              sx={{ ml: "-10px", mr: "-2px", color: "var(--text-secondary)" }}
              aria-expanded={!twitchCollapsed}
              aria-label={twitchCollapsed ? ShellMessages.openSidebar() : ShellMessages.foldSidebar()}
              onClick={() => onTwitchCollapsedChange?.(!twitchCollapsed)}
              data-testid="twitch-fold"
            >
              <ExpandMoreIcon
                fontSize="small"
                className={clsx(styles.chevron, twitchCollapsed && styles.chevronCollapsed)}
              />
            </IconButton>
          </Tooltip>
          <TwitchGlyph size={18} />
          <h2 className={clsx(styles.heading, streams.length > 0 && styles.headingBeforeCount)}>
            {TwitchMessages.twitch()}
          </h2>
          {/* How many are live, in a bubble after the heading, collapsed too. */}
          {streams.length > 0 && (
            <span className={styles.streamCount} data-testid="twitch-count">
              {streams.length}
            </span>
          )}
          {!twitchCollapsed && twitchAction}
        </div>
        {!twitchCollapsed && streams.length > 0 && (
          <div className={styles.twitchCards}>
            {streams.map((s) => (
              <TwitchStreamCard key={s.uid} stream={s} />
            ))}
          </div>
        )}
      </section>
    );
  }

  /** The games with live games, as their pictures alone (Home's chips folded): a click picks a game or unpicks it,
   * and with any picked, Reset (a round arrow after them) unpicks them all. Only with games of two games or more. */
  function renderGameFilter() {
    return (
      <div className={styles.gameFilter} data-testid="live-game-filter">
        {filterGames.map((id) => {
          const on = pickedGames.includes(id);
          // Home's chips' fill: the game's colour, Project+'s the launcher's own.
          const color = liveGameColor(id);
          const name = liveGameName(id);
          return (
            <Tooltip key={id} title={name} placement="top" enterDelay={300} disableInteractive={true}>
              <button
                type="button"
                className={clsx(chipStyles.chip, chipStyles.iconOnly, on && chipStyles.on, styles.gameToggle)}
                style={on && color ? { backgroundColor: color, borderColor: color } : undefined}
                aria-pressed={on}
                aria-label={name}
                onClick={() => setPickedGames(pickedAfter(pickedGames, id))}
                data-testid={`live-game-filter-${id}`}
              >
                {gameArt ? (
                  <span className={clsx(chipStyles.art, styles.gameToggleArt)}>{gameArt(id, 22)}</span>
                ) : (
                  <span className={styles.gameInitial}>{name.charAt(0)}</span>
                )}
              </button>
            </Tooltip>
          );
        })}
        {pickedGames.length > 0 && (
          <Tooltip title={Messages.resetFilter()} placement="top" enterDelay={300} disableInteractive={true}>
            <IconButton
              size="small"
              sx={{ color: "var(--text-secondary)" }}
              aria-label={Messages.resetFilter()}
              onClick={() => setPickedGames([])}
              data-testid="live-game-filter-reset"
            >
              <RefreshIcon fontSize="small" />
            </IconButton>
          </Tooltip>
        )}
      </div>
    );
  }

  function renderListControls() {
    return (
      <>
        {state.kind === "ready" && (
          <ModeFilter
            // (Of the picked games' live games.)
            games={state.games.filter((g) => isPicked(g, pickedGames, []))}
            picked={pickedModes}
            onChange={setPickedModes}
          />
        )}
        <InputBase
          className={styles.search}
          placeholder={Messages.search()}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          inputProps={{ "aria-label": Messages.search(), "data-testid": "search" }}
          endAdornment={
            <InputAdornment position="end">
              <IconButton
                size="small"
                onClick={() => setSearch("")}
                disabled={search.length === 0}
                aria-label={Messages.clearSearch()}
              >
                {search.length > 0 ? <CloseIcon fontSize="inherit" /> : <SearchIcon fontSize="inherit" />}
              </IconButton>
            </InputAdornment>
          }
        />
        <Select
          size="small"
          value={sort}
          onChange={(e) => onSortChange?.(e.target.value as LiveSort)}
          className={styles.sort}
          inputProps={{ "aria-label": Messages.sort(), "data-testid": "sort" }}
        >
          <MenuItem value="newest">{Messages.sortNewest()}</MenuItem>
          <MenuItem value="elo">{Messages.sortElo()}</MenuItem>
        </Select>
      </>
    );
  }

  function renderBody() {
    switch (state.kind) {
      case "logged-out":
        return (
          <div className={styles.centered}>
            <LockOutlinedIcon style={{ fontSize: 48 }} />
            <p>{Messages.loggedOut()}</p>
            <Button color="secondary" variant="outlined" onClick={onLogIn}>
              {Messages.logIn()}
            </Button>
          </div>
        );
      case "loading":
        return (
          <div className={styles.centered}>
            <CircularProgress color="inherit" />
          </div>
        );
      case "unreachable":
        return (
          <div className={styles.centered}>
            <CloudOffOutlinedIcon style={{ fontSize: 48 }} />
            <p>{Messages.unreachable()}</p>
            <Button color="secondary" onClick={onRetry}>
              {Messages.retry()}
            </Button>
          </div>
        );
      case "ready": {
        if (state.games.length === 0) {
          return (
            <div className={styles.centered}>
              <LiveTvOutlinedIcon style={{ fontSize: 48 }} />
              <div>
                <p>{Messages.noGames()}</p>
                <p>{Messages.noGamesHint()}</p>
              </div>
            </div>
          );
        }
        if (listed.length === 0 && !searching && featured && isPicked(featured, pickedGames, pickedModes)) {
          return null;
        }
        if (listed.length === 0 && !searching) {
          // The picked games and modes have no live game now (the featured game above can be another game's).
          return (
            <div className={styles.centered}>
              <LiveTvOutlinedIcon style={{ fontSize: 48 }} />
              <div>
                <p>{Messages.noGames()}</p>
                <p>{Messages.noGamesHint()}</p>
              </div>
              {filtering && (
                <Button
                  color="secondary"
                  startIcon={<RefreshIcon />}
                  onClick={resetFilters}
                  data-testid="live-games-empty-reset"
                >
                  {Messages.resetFilter()}
                </Button>
              )}
            </div>
          );
        }
        if (listed.length === 0) {
          return (
            <div className={styles.centered}>
              <SearchOffOutlinedIcon style={{ fontSize: 48 }} />
              <p>{Messages.noMatch(search.trim())}</p>
            </div>
          );
        }
        return (
          <ul ref={listRef} className={styles.list}>
            {listed.slice(0, rows.shown).map((game) => (
              <li key={game.id} data-game-id={game.id}>
                <LiveGameRow
                  game={game}
                  own={uid != null && game.players.some((p) => p.uid === uid)}
                  watching={watchedId === game.id}
                  starting={startingId === game.id}
                  busy={startingId != null}
                  fresh={freshIds?.has(game.id) ?? false}
                  onWatch={onWatch}
                />
              </li>
            ))}
            {/* The rows left out come as this marker nears the view (useRowsShown). */}
            {rows.shown < listed.length && <li ref={rows.marker} className={styles.more} aria-hidden={true} />}
          </ul>
        );
      }
    }
  }
};

function watchingStatus(watching: SpectateViewProps["watching"]): string | null {
  if (!watching) {
    return null;
  }
  if (watching.waitingForGame) {
    return Messages.statusWaiting();
  }
  switch (watching.status) {
    case "connecting":
      return Messages.statusConnecting();
    case "reconnecting":
      return Messages.statusReconnecting();
    default:
      return null;
  }
}

/** A live game's player: their hover card, and the player menu on a right click; Twitch's logo after it while they're
 * live (it opens the stream; the row is a button, so the logo is not one). */
const LivePlayerName = ({ player }: { player: LivePlayer }) => {
  const onContextMenu = usePlayerMenuOpener(player);
  const stream = React.useContext(StreamsContext).get(player.uid);
  return (
    <>
      <MiniProfileTooltip uid={player.uid}>
        <span className={styles.name} onContextMenu={onContextMenu} data-player-menu={onContextMenu ? "" : undefined}>
          {player.displayName}
        </span>
      </MiniProfileTooltip>
      {stream && (
        <Tooltip title={TwitchMessages.account(stream.login)} disableInteractive={true}>
          <span
            className={styles.twitchMark}
            data-own-click=""
            data-testid="twitch-live"
            onClick={(e) => {
              e.stopPropagation();
              openTwitch(stream.login);
            }}
          >
            <TwitchGlyph size={13} />
          </span>
        </Tooltip>
      )}
    </>
  );
};

/**
 * A live player's stock icon: P+'s icon of their character, also in a mod's game when P+ has that character; a mod's
 * own fighter gets the game's picture in a circle in its place.
 */
const LiveStock = ({
  player,
  game,
  className,
  size,
}: {
  player: LivePlayer;
  game: LiveGameEntry;
  className: string;
  size: number;
}) => {
  const gameArt = React.useContext(GameArtContext);
  useEnsureGameCharacterIcons(game.build);
  const src = getGameCharacterIcon(game.build, player.characterId, player.costume);
  const name = getGameCharacterName(game.build, player.characterId);
  if (src) {
    return (
      <CharacterNameTooltip name={name}>
        <img className={className} src={src} alt={name ?? ""} />
      </CharacterNameTooltip>
    );
  }
  return (
    <span className={clsx(className, styles.stockPlaceholder)} data-testid="stock-placeholder">
      {gameArt?.(liveGameOf(game), size, true)}
    </span>
  );
};

/**
 * In place of a stage's picture when the player has none for it: stage pictures come off the player's own copy of
 * the game, so a game that isn't on this computer (vBrawl on a Mac with only P+) has none. The game's picture (its
 * logo, or its box art) on a tile of the game's colour; a landscape where the launcher has no picture of the game.
 */
const StagePlaceholder = ({
  game,
  className,
  artSize,
}: {
  game: LiveGameEntry;
  className: string;
  /** The game's picture's size (it is square): about three quarters of the tile's height. */
  artSize: number;
}) => {
  const gameArt = React.useContext(GameArtContext);
  const id = liveGameOf(game);
  const art = gameArt?.(id, artSize);
  return (
    <span
      className={clsx(className, styles.stagePlaceholder)}
      style={{ "--game": liveGameColor(id) ?? DEFAULT_THEME_COLOR } as React.CSSProperties}
      data-testid="stage-placeholder"
    >
      {art ? (
        <span className={styles.stagePlaceholderArt}>{art}</span>
      ) : (
        <LandscapeOutlinedIcon style={{ fontSize: Math.round(artSize * 0.7) }} />
      )}
    </span>
  );
};

/** A live player's flag, when their profile shows one (bug report #407). */
const LiveFlag = ({ player }: { player: LivePlayer }) =>
  player.country ? (
    <Flag code={player.country} height={12} title={countryName(player.country)} className={styles.flag} />
  ) : null;

/** A live player's rank in the game's ladder, before their character (bug report #1044); nothing while placing or
 * unranked. */
const LiveRankBadge = ({ player }: { player: LivePlayer }) =>
  player.rank ? (
    <span className={styles.rank} data-testid="live-rank" {...OWN_TOOLTIP}>
      <RankBadge rank={player.rank} size="inline" />
    </span>
  ) : null;

/**
 * Who plays, in one of three shapes only (Sarah's board): all on one line; the first side on one line and "vs" with
 * the second side on the next; or, when a side doesn't fit on a line, each player on a line of their own ("vs" before
 * the second side's first). Never a side half wrapped beside one that isn't: the row measures its widest side.
 */
const SidesCell = ({ sides, game }: { sides: LivePlayer[][]; game: LiveGameEntry }) => {
  const ref = useRef<HTMLDivElement>(null);
  const [stacked, setStacked] = useState(false);
  const who = sides
    .map((side) => side.map((p) => `${p.uid}:${p.displayName}:${p.country}:${!!p.rank}`).join("&"))
    .join("|");
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) {
      return;
    }
    const check = () => {
      // Each side laid out on one line for a moment, measured, before paint.
      const was = el.dataset.stacked;
      delete el.dataset.stacked;
      const widest = Math.max(0, ...Array.from(el.children).map((c) => (c as HTMLElement).scrollWidth));
      if (was !== undefined) {
        el.dataset.stacked = was;
      }
      setStacked(widest > el.clientWidth + 0.5);
    };
    check();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(check);
    observer.observe(el);
    return () => observer.disconnect();
    // Measured again when the players change (not on each clock tick's new array).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [who]);
  return (
    <div ref={ref} className={styles.players} data-testid="live-players" data-stacked={stacked ? "" : undefined}>
      {sides.map((side, i) => (
        <span key={i} className={styles.side}>
          {side.map((p, j) => (
            <span key={p.uid} className={styles.player}>
              {i > 0 && j === 0 && <span className={styles.vs}>{Messages.vs()}</span>}
              <LiveRankBadge player={p} />
              <LiveStock player={p} game={game} className={styles.stock} size={20} />
              <LiveFlag player={p} />
              <LivePlayerName player={p} />
              {j < side.length - 1 && <span className={styles.vs}>{Messages.and()}</span>}
            </span>
          ))}
        </span>
      ))}
    </div>
  );
};

export const LiveGameRow = React.memo(function LiveGameRow({
  game,
  own,
  watching,
  starting,
  busy,
  fresh,
  onWatch,
}: {
  game: LiveGameEntry;
  /** The player plays in it: no Watch. */
  own: boolean;
  /** It is the game being watched. */
  watching: boolean;
  starting: boolean;
  /** Another watch is starting. */
  busy: boolean;
  fresh: boolean;
  onWatch: (game: LiveGameEntry) => void;
}) {
  const over = game.game.state === "over";
  const disabled = own;
  const tooltip = own ? Messages.yourGameTooltip() : over ? Messages.watchEndedTooltip() : Messages.watchTooltip();
  const sides = sidesOf(game);
  const time =
    game.game.state === "playing" ? (
      <GameClock startedAt={game.game.startedAt} />
    ) : game.game.state === "between" ? (
      Messages.betweenGames()
    ) : (
      Messages.ended()
    );
  const spectators = game.spectators ?? 0;
  // (a mod's stage ids name its own stages: its own icons, from the player's card of it)
  const stageIconOf = useStageIcon(game.build);
  const stageIcon = stageIconOf(game.game.stageId);
  // Dragged onto Multiview's window (docs/design/multiview.md), while it is open.
  const drag = useMultiviewDragContext();

  return (
    <RowTooltip title={tooltip} placement="top" enterDelay={600} disableInteractive={true}>
      <button
        type="button"
        className={clsx(styles.row, disabled && styles.disabled, watching && styles.watchingRow, fresh && styles.fresh)}
        aria-disabled={disabled || busy}
        data-stream={game.id}
        onPointerDown={drag && !disabled ? (e) => drag.onPointerDown(e, game) : undefined}
        onClick={() => {
          if (drag?.endedDrag()) {
            return;
          }
          if (!disabled && !busy && !watching) {
            onWatch(game);
          }
        }}
      >
        {stageIcon ? (
          <img className={styles.stageThumb} src={stageIcon} alt="" />
        ) : (
          <StagePlaceholder game={game} className={styles.stageThumb} artSize={36} />
        )}
        <SidesCell sides={sides} game={game} />
        {/* The game's facts in one column at the right (bug report #407, Sarah's pick "A" of the mockups): the clock
            and the watchers over the mode, game and score; the stage is its picture's. The names get the rest. */}
        <div className={styles.meta}>
          <span className={styles.metaTop}>
            <span
              className={clsx(styles.time, game.game.state === "playing" && styles.live, over && styles.ended)}
              data-testid="game-time"
            >
              {game.game.state === "playing" && <span className={styles.liveDot} />}
              {time}
            </span>
            <RowTooltip title={Messages.spectators(spectators)} placement="top" disableInteractive={true}>
              <span className={styles.eye} data-testid="spectators">
                <VisibilityOutlinedIcon style={{ fontSize: 15 }} />
                {spectators}
              </span>
            </RowTooltip>
          </span>
          <span className={styles.metaGame}>
            <ModeLine game={game} /> · {Messages.gameScore(game.game.number, setScore(game))}
          </span>
        </div>
        <span className={styles.action}>
          {starting ? (
            <CircularProgress color="inherit" size={14} />
          ) : own ? (
            Messages.yourGame()
          ) : watching ? (
            Messages.watching()
          ) : (
            <ChevronRightIcon style={{ fontSize: 20 }} aria-label={Messages.watch()} />
          )}
        </span>
      </button>
    </RowTooltip>
  );
});

/**
 * The game shown above the list: the highest-rated one the player can watch (the newest without ratings). A 1v1 comes
 * before any 2v2 or free-for-all, whatever their ratings (Sarah's board, 2026-11-14).
 */
export function pickFeatured(games: readonly LiveGameEntry[], uid?: string): LiveGameEntry | null {
  const watchable = games.filter((g) => g.game.state !== "over" && !(uid && g.players.some((p) => p.uid === uid)));
  const singles = watchable.filter((g) => !g.isTeams && g.players.length === 2);
  return sortLiveGames(singles.length > 0 ? singles : watchable, "elo")[0] ?? null;
}

/**
 * The game above the list (docs/design/launcher-redesign.md §7): its stage, the clock, mode, game and score and the
 * players watching, then each side as [rank] [character] [name] vs [name] [character] [rank], and Watch. When the players
 * wrap onto more lines, every side reads [rank] [character] [name] (Sarah's board): mirrored only while all are on one
 * line. Beside the Twitch row's cards it is a card too (`card`), with the same facts.
 */
const FeaturedGame = ({
  game,
  watching,
  starting,
  busy,
  onWatch,
  card = false,
}: {
  game: LiveGameEntry;
  watching: boolean;
  starting: boolean;
  busy: boolean;
  onWatch: (game: LiveGameEntry) => void;
  /** As a card beside the Twitch row's streams, instead of the wide box. */
  card?: boolean;
}) => {
  // (a mod's stage ids name its own stages: its own icons, from the player's card of it)
  const stageIconOf = useStageIcon(game.build);
  const stageIcon = stageIconOf(game.game.stageId);
  const sides = sidesOf(game);
  const playing = game.game.state === "playing";
  // Dragged onto Multiview's window (docs/design/multiview.md), while it is open.
  const drag = useMultiviewDragContext();
  const onPointerDown = drag ? (e: React.PointerEvent<HTMLElement>) => drag.onPointerDown(e, game) : undefined;
  const playersRef = useRef<HTMLDivElement>(null);
  const [wrapped, setWrapped] = useState(false);
  const who = sides.map((side) => side.map((p) => `${p.uid}:${p.displayName}:${!!p.rank}`).join("&")).join("|");
  useLayoutEffect(() => {
    const el = playersRef.current;
    if (!el) {
      return;
    }
    // Wrapped when the last side sits below the first. Mirroring doesn't change a side's width, so no flip-flop.
    const check = () => {
      const first = el.firstElementChild as HTMLElement | null;
      const last = el.lastElementChild as HTMLElement | null;
      setWrapped(!!first && !!last && last.offsetTop > first.offsetTop + first.offsetHeight / 2);
    };
    check();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(check);
    observer.observe(el);
    return () => observer.disconnect();
    // Measured again when the players change (not on each clock tick's new array).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [who]);
  const person = (p: LivePlayer, mirrored: boolean) => {
    const parts = [
      <LiveRankBadge key="rank" player={p} />,
      <LiveStock key="stock" player={p} game={game} className={styles.featuredStock} size={28} />,
      <LiveFlag key="flag" player={p} />,
      <LivePlayerName key="name" player={p} />,
    ];
    return <span className={styles.featuredPlayer}>{mirrored ? parts.reverse() : parts}</span>;
  };
  const clock = (
    <span className={clsx(styles.time, playing && styles.live)}>
      {playing && <span className={styles.liveDot} />}
      {playing ? <GameClock startedAt={game.game.startedAt} /> : Messages.betweenGames()}
    </span>
  );
  const eye = (
    <span className={styles.eye}>
      <VisibilityOutlinedIcon style={{ fontSize: card ? 13 : 16 }} />
      {game.spectators ?? 0}
    </span>
  );
  const players = (
    <div
      ref={playersRef}
      className={styles.featuredPlayers}
      data-testid="featured-players"
      data-wrapped={wrapped ? "" : undefined}
    >
      {sides.map((side, i) => (
        <React.Fragment key={i}>
          {i > 0 && <span className={styles.vs}>{Messages.vs()}</span>}
          <span className={clsx(styles.featuredSide, i === 0 ? styles.sideP1 : styles.sideP2)}>
            {side.map((p, j) => (
              <React.Fragment key={p.uid}>
                {j > 0 && <span className={styles.vs}>{Messages.and()}</span>}
                {person(p, i > 0 && !wrapped)}
              </React.Fragment>
            ))}
          </span>
        </React.Fragment>
      ))}
    </div>
  );
  const watch = () => {
    if (!busy && !watching && !drag?.endedDrag()) {
      onWatch(game);
    }
  };
  // A double click anywhere on it watches, as on a row; not one on what has a click of its own (Watch, the card's
  // picture, a tournament's name, Twitch's logo) or in a player's hover card, a portal whose clicks React bubbles.
  const onDoubleClick = (e: React.MouseEvent<HTMLElement>) => {
    const target = e.target as Element;
    if (e.currentTarget.contains(target) && !target.closest("button, [role=link], [data-own-click]")) {
      watch();
    }
  };
  const watchButton = (
    <Button
      variant="contained"
      size={card ? "small" : "medium"}
      className={styles.featuredWatch}
      disabled={busy || watching}
      onClick={(e) => {
        e.stopPropagation();
        watch();
      }}
      startIcon={starting ? <CircularProgress color="inherit" size={card ? 14 : 16} /> : undefined}
      data-testid="featured-watch"
    >
      {watching ? Messages.watching() : Messages.watch()}
    </Button>
  );
  if (card) {
    // A card a little bigger than a stream's, as they are: the stage for a picture (its frame cut off), the clock
    // and the players watching in a pill on it, Watch in its corner; the players and the game under it.
    return (
      <section
        className={styles.featuredCard}
        data-testid="featured-game"
        data-stream={game.id}
        onPointerDown={onPointerDown}
        onDoubleClick={onDoubleClick}
      >
        {/* The picture watches too, as a stream's does (the button in it is the keyboard's and the controller's). */}
        <div
          className={clsx(styles.cardPicture, !busy && !watching && styles.cardWatchable)}
          onClick={watch}
          data-own-click=""
          data-testid="featured-picture"
        >
          {stageIcon ? (
            <img className={styles.cardStage} src={stageIcon} alt="" draggable={false} />
          ) : (
            <StagePlaceholder game={game} className={styles.cardPlaceholder} artSize={68} />
          )}
          <span className={styles.cardPill}>
            {clock}
            {eye}
          </span>
          {watchButton}
        </div>
        {players}
        <div className={styles.cardLine}>
          <ModeLine game={game} /> · {Messages.gameScore(game.game.number, setScore(game))}
        </div>
      </section>
    );
  }
  return (
    <section
      className={styles.featured}
      data-testid="featured-game"
      data-stream={game.id}
      onPointerDown={onPointerDown}
      onDoubleClick={onDoubleClick}
    >
      {stageIcon ? (
        <img className={styles.featuredStage} src={stageIcon} alt="" />
      ) : (
        <StagePlaceholder game={game} className={styles.featuredStage} artSize={64} />
      )}
      <div className={styles.featuredText}>
        <div className={styles.featuredLine}>
          {clock}
          <span className={styles.mode}>
            <ModeLine game={game} />
          </span>
          <span>{Messages.gameScore(game.game.number, setScore(game))}</span>
          {eye}
        </div>
        {players}
      </div>
      {watchButton}
    </section>
  );
};
