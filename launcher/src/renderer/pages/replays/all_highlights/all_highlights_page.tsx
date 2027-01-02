/**
 * Replays > Highlights: every replay's highlights and L+R+Z clips in one list (the replays crate's highlights/all_highlights.rs
 * finds them: the ones already known at once, the others as they are found, one replay at a time),
 * playable and renderable as on a replay's stats page. A select at the start of the toolbar: All
 * highlights, My Highlights (this machine's player's: the replay's recorder), Opponent Highlights
 * (anyone's not on my side), L+R+Z Highlights (the clips), Manual Clips (the playback Dolphin's
 * seek bar clips, manual_clips.ts), or Favorites (the starred ones, favorites.ts), the same list of
 * fewer rows. The player search above the list (Match history's, player_search.tsx) keeps the rows of every player
 * tagged, and of a player whose name or code has what is typed. The fighter picker beside it (the Skins page's) keeps
 * the rows of one fighter: its highlights, not those on it.
 * The filters under the toolbar (highlight_filter.tsx) list the highlights that fit the player's own idea of
 * one in place of the detector's, and those alone: no clips (they have their own lists). Favorites is not filtered.
 * Newest first unless Best first is picked: newest first is every row by its game's date, clips with
 * their game's highlights (a clip row marked with its kind's icon); best first is the highlights by
 * score, then the hotkey clips, then the manual clips, each kind under its heading.
 */
import { currentClipButtons, hotkeyLabel } from "@common/clip_hotkey";
import ContentCutIcon from "@mui/icons-material/ContentCut";
import CropIcon from "@mui/icons-material/Crop";
import GroupIcon from "@mui/icons-material/Group";
import PersonIcon from "@mui/icons-material/Person";
import StarIcon from "@mui/icons-material/Star";
import VideoLibraryIcon from "@mui/icons-material/VideoLibrary";
import LinearProgress from "@mui/material/LinearProgress";
import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import type { GameHighlights, HighlightCriteria, HighlightPlayer, ReplayHighlights } from "@replays/highlights/types";
import { CLIP_BEFORE_SECONDS } from "@replays/highlights/types";
import type { ReplayPlayer } from "@replays/types";
import React, { useEffect, useMemo, useState } from "react";

import { ReplayPlayerSearch } from "@/components/player_search/replay_player_search";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useReplayFilter } from "@/lib/hooks/use_replay_filter";
import { useSetting } from "@/lib/hooks/use_settings";
import { useShowInReplays } from "@/pages/match_history/list_view";
import { favoriteKey, useFavoriteHighlights } from "@/pages/replays/replay_file_stats/highlights/favorites";
import type { HighlightEntry } from "@/pages/replays/replay_file_stats/highlights/highlight_list";
import { comboOfManyName, HighlightRows } from "@/pages/replays/replay_file_stats/highlights/highlight_list";
import { useHotkeyClips } from "@/pages/replays/replay_file_stats/highlights/hotkey_clips";
import { manualClipEntry, useManualClips } from "@/pages/replays/replay_file_stats/highlights/manual_clips";
import { replayGamesOf, replayShown, usePublishReplayGames } from "@/pages/replays/replay_game_chips";
import { fighterName, FighterPicker } from "@/pages/skins/fighter";
import { useServices } from "@/services";

import { AllHighlightsMessages as Messages } from "./all_highlights_page.messages";
import styles from "./all_highlights_page.module.css";
import { isOfCharacter } from "./character_rows";
import { FiltersButton, FiltersPanel, isFiltering } from "./highlight_filter";
import { useFilteredHighlights, useStarredStrings } from "./use_filtered_highlights";

type Sort = "best" | "newest";
type View = "all" | "mine" | "opponents" | "clips" | "manual" | "favorites";

/** `a` and `b` are on the same side: the same player, or teammates in a team battle. */
const sameSide = (game: ReplayHighlights, a: number, b: number) => {
  if (a === b) {
    return true;
  }
  if (!game.isTeams) {
    return false;
  }
  const team = (port: number) => game.players.find((p) => p.port === port)?.teamId ?? null;
  return team(a) != null && team(a) === team(b);
};

type Who = (p: HighlightPlayer) => boolean;

/** Has `query` (lower case) in their name or code. */
const named =
  (query: string): Who =>
  (p) =>
    p.displayName.toLowerCase().includes(query) || p.connectCode.toLowerCase().includes(query);

/** A player tagged in the search (by their code). */
const coded =
  (code: string): Who =>
  (p) =>
    p.connectCode.toLowerCase() === code;

/** A player of the game is `who`. */
const hasPlayer = (game: ReplayHighlights, who: Who) => game.players.some(who);

/**
 * A player the row shows is `who`: a highlight's attacker and victim (in teams, with their
 * teammates), not the others in the game (a free-for-all's third player); anyone in the game of a
 * hotkey clip or a manual clip, whose rows show every player (bug report #1065: a hotkey clip was
 * found by the player who made it only, so never by their opponent).
 */
const rowHasPlayer = (e: HighlightEntry, who: Who) => {
  const { row, game } = e;
  if (row.kind !== "highlight") {
    return hasPlayer(game, who);
  }
  const ports = [row.attackerPort, row.victimPort];
  return game.players.some((p) => ports.some((port) => sameSide(game, port, p.port)) && who(p));
};

export const AllHighlightsPage = React.memo(() => {
  const { replayService } = useServices();
  const showInReplays = useShowInReplays();
  const [detectionOff] = useSetting("disableHighlightDetection");
  const [clipOnLrz] = useSetting("clipOnLrz");
  const [clipHotkeys] = useSetting("clipHotkeys");
  const hotkey = hotkeyLabel(currentClipButtons(clipHotkeys));
  const [games, setGames] = useState<Map<string, GameHighlights>>(new Map());
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [sort, setSort] = useState<Sort>("newest");
  const [view, setView] = useState<View>("all");
  const [search, setSearch] = useState("");
  const [tagged, setTagged] = useState<ReplayPlayer[]>([]);
  const [character, setCharacter] = useState<number | null>(null);
  const { favorites } = useFavoriteHighlights();
  // The game chips (shared with the Replays tab): the games the highlights' replays were played on.
  const pickedGames = useReplayFilter((s) => s.pickedGames);
  const { clips: manualClips } = useManualClips();
  const { isRemoved } = useHotkeyClips();
  // Favorites keeps the rows unstarred while it is open (starred again in a click), not moving the others up.
  const [shown, setShown] = useState<ReadonlySet<string>>(new Set());
  const openView = (next: View) => {
    setShown(new Set(favorites));
    setView(next);
  };

  // The filter, kept until it is reset: the highlights that fit it are listed in place of the detector's.
  const [criteria, setCriteria] = useLocalStorage<HighlightCriteria>("highlightFilter", {});
  const [filterOpen, setFilterOpen] = useLocalStorage("highlightFilterOpen", false);
  const filterable = !detectionOff && (view === "all" || view === "mine" || view === "opponents");
  const filtering = filterable && isFiltering(criteria);
  const filtered = useFilteredHighlights({
    criteria,
    on: filtering,
    open: filterOpen && filterable,
    whose: view === "mine" || view === "opponents" ? view : "all",
    order: sort,
  });
  const starredStrings = useStarredStrings(shown, view === "favorites");

  // What is known at once, then the replays not looked at yet as they are found.
  useEffect(() => {
    let live = true;
    setLoading(true);
    setGames(new Map());
    setProgress(null);
    const off = replayService.onAllHighlights((event) => {
      if (!live) {
        return;
      }
      setProgress({ done: event.done, total: event.total });
      if (event.game) {
        const game = event.game;
        setGames((m) => new Map(m).set(game.path, game));
      }
    });
    replayService
      .getAllHighlights()
      .then(({ games: known, pending, total }) => {
        if (!live) {
          return;
        }
        setGames((m) => new Map([...known.map((g) => [g.path, g] as const), ...m]));
        setProgress((p) => p ?? (pending > 0 ? { done: total - pending, total } : null));
      })
      .catch((err) => live && setError(err instanceof Error ? err.message : String(err)))
      .finally(() => live && setLoading(false));
    return () => {
      live = false;
      off();
    };
  }, [replayService, detectionOff, clipOnLrz, clipHotkeys]);

  const query = search.trim().toLowerCase();
  // Every player tagged, and one with what is typed.
  const whos = useMemo(
    () => [...tagged.map((p) => coded(p.connectCode.toLowerCase())), ...(query ? [named(query)] : [])],
    [tagged, query],
  );
  const searching = whos.length > 0;
  const entries = useMemo(() => {
    const all = [...games.values()];
    const strings = (found: GameHighlights[]): HighlightEntry[] =>
      found.flatMap((g) =>
        g.highlights.highlights.map((row) => ({
          key: `${g.path}#s${row.firstHitFrame}-${row.attackerPort}-${row.victimPort}`,
          path: g.path,
          game: g.highlights,
          row,
          date: g.date,
        })),
      );
    let highlights: HighlightEntry[] = filtering
      ? strings(filtered.found?.games ?? [])
      : all.flatMap((g) =>
          g.highlights.highlights.map((row, i) => ({
            key: `${g.path}#h${i}`,
            path: g.path,
            game: g.highlights,
            row,
            date: g.date,
          })),
        );
    if (view === "favorites") {
      // (Those of them the detector's list has too are there already.)
      const listed = new Set(highlights.map(favoriteKey));
      highlights = [...highlights, ...strings(starredStrings).filter((e) => !listed.has(favoriteKey(e)))];
    }
    let clips: HighlightEntry[] = all.flatMap((g) =>
      g.highlights.clips
        .map((row, i) => ({ key: `${g.path}#c${i}`, path: g.path, game: g.highlights, row, date: g.date }))
        .filter(({ path, row }) => !isRemoved(path, row)),
    );
    // Newest saved first.
    let manual: HighlightEntry[] = [...manualClips]
      .sort((a, b) => b.savedAt.localeCompare(a.savedAt))
      .map((c) => manualClipEntry(c, games.get(c.path)?.highlights))
      .filter((e) => whos.every((who) => hasPlayer(e.game, who)));
    // The games the filter's icons picked, when any are.
    if (pickedGames.length > 0) {
      const kept = (e: HighlightEntry) => replayShown(e.game.gameBuild, pickedGames);
      highlights = highlights.filter(kept);
      clips = clips.filter(kept);
      manual = manual.filter(kept);
    }
    if (character !== null) {
      const kept = (e: HighlightEntry) => isOfCharacter(e, character);
      highlights = highlights.filter(kept);
      clips = clips.filter(kept);
      manual = manual.filter(kept);
    }
    // (A replay that doesn't say which player recorded it is in neither mine nor my opponents'.)
    const attacker = (e: HighlightEntry) => (e.row.kind === "highlight" ? e.row.attackerPort : 0);
    if (filtering) {
      // Only what fits: a clip has nothing the filter measures. Listed all the same, a player's 2,618 hotkey clips were
      // selected by Ctrl+A with the "34 highlights" the filter counted, and rendered (bug report #1275).
      clips = [];
      manual = [];
    }
    if (view === "mine") {
      highlights = highlights.filter((e) => e.game.recorderPort != null && attacker(e) === e.game.recorderPort);
      clips = [];
      manual = [];
    } else if (view === "opponents") {
      highlights = highlights.filter((e) => {
        const me = e.game.recorderPort;
        return me != null && !sameSide(e.game, attacker(e), me);
      });
      clips = [];
      manual = [];
    } else if (view === "clips") {
      highlights = [];
      manual = [];
    } else if (view === "manual") {
      highlights = [];
      clips = [];
    } else if (view === "favorites") {
      const listed = (e: HighlightEntry) => favorites.has(favoriteKey(e)) || shown.has(favoriteKey(e));
      highlights = highlights.filter(listed);
      clips = clips.filter(listed);
      manual = manual.filter(listed);
    }
    // (A game's rows together, in the order they play: two games of the same minute don't mix.)
    const newest = (a: HighlightEntry, b: HighlightEntry) =>
      (b.date ?? "").localeCompare(a.date ?? "") || a.path.localeCompare(b.path) || a.row.startFrame - b.row.startFrame;
    const score = (e: HighlightEntry) => (e.row.kind === "highlight" ? e.row.score : 0);
    if (searching) {
      highlights = highlights.filter((e) => whos.every((who) => rowHasPlayer(e, who)));
      clips = clips.filter((e) => whos.every((who) => rowHasPlayer(e, who)));
    }
    if (sort === "newest" && view !== "manual") {
      // Every kind by its game's date (bug reports #501, #516): clips after all the highlights were
      // below every game's highlights, so a clip just made was at the very bottom and looked unsaved.
      return [...highlights, ...clips, ...manual].sort(newest);
    }
    highlights.sort((a, b) => score(b) - score(a) || newest(a, b));
    clips.sort(newest);
    return [...highlights, ...clips, ...manual];
  }, [
    games,
    sort,
    view,
    favorites,
    shown,
    whos,
    searching,
    manualClips,
    isRemoved,
    pickedGames,
    character,
    filtering,
    filtered.found,
    starredStrings,
  ]);
  const highlightCount = useMemo(() => entries.filter((e) => e.row.kind === "highlight").length, [entries]);
  const highlightGames = useMemo(
    () =>
      replayGamesOf([
        ...[...games.values()].map((g) => g.highlights.gameBuild),
        ...manualClips.map((c) => c.gameBuild ?? games.get(c.path)?.highlights.gameBuild),
      ]),
    [games, manualClips],
  );
  usePublishReplayGames(highlightGames);

  // The replays being looked through: for the detector's list, or for the filter's.
  const looked = filtering ? filtered.progress : progress;
  const finding = looked != null && looked.done < looked.total;
  const waiting = filtering ? filtered.found === null && filtered.error === null : loading;
  const failed = filtering ? filtered.error : error;
  const searchWords = [...tagged.map((p) => p.connectCode), search.trim()].filter(Boolean).join(", ");
  const noMatch = () =>
    searching
      ? Messages.noMatch(searchWords)
      : character !== null
      ? Messages.noneOf(fighterName(character))
      : filtering
      ? Messages.noneFit()
      : null;
  const emptyNote =
    view === "manual"
      ? entries.length === 0
        ? noMatch() ?? Messages.noManual()
        : null
      : failed != null
      ? Messages.couldNotLoad(failed)
      : detectionOff && !clipOnLrz && entries.length === 0
      ? Messages.detectionOff()
      : (view === "mine" || view === "opponents") && detectionOff
      ? Messages.highlightsOff()
      : view === "clips" && !clipOnLrz
      ? Messages.clipsOff()
      : !waiting && !finding && entries.length === 0
      ? noMatch() ??
        (view === "favorites"
          ? Messages.noFavorites()
          : view === "mine"
          ? Messages.noMine()
          : view === "opponents"
          ? Messages.noOpponents()
          : view === "clips"
          ? Messages.noClips(hotkey, CLIP_BEFORE_SECONDS)
          : Messages.none())
      : null;

  // The categories as a select at the start of the toolbar (Sarah's board, 2026-11-15: with the app's sidebar and the
  // players' rail, a column of them left the list too little room), each with its icon and, for the clips, how to make
  // them.
  const views: { id: View; icon: React.ReactNode; label: string; hint?: string }[] = [
    { id: "all", icon: <VideoLibraryIcon fontSize="small" />, label: Messages.allHighlights() },
    { id: "mine", icon: <PersonIcon fontSize="small" />, label: Messages.myHighlights() },
    { id: "opponents", icon: <GroupIcon fontSize="small" />, label: Messages.opponentHighlights() },
    {
      id: "clips",
      icon: <ContentCutIcon fontSize="small" />,
      label: Messages.lrzHighlights(),
      hint: Messages.lrzHint(hotkey, CLIP_BEFORE_SECONDS),
    },
    { id: "manual", icon: <CropIcon fontSize="small" />, label: Messages.manualClips(), hint: Messages.manualHint() },
    { id: "favorites", icon: <StarIcon fontSize="small" />, label: Messages.favorites() },
  ];
  const viewSelect = (
    <Select
      size="small"
      value={view}
      onChange={(e) => openView(e.target.value as View)}
      className={styles.viewSelect}
      data-testid="highlights-view"
      renderValue={(id) => {
        const v = views.find((x) => x.id === id);
        return (
          <span className={styles.viewValue}>
            {v?.icon}
            <span className={styles.viewName}>{v?.label}</span>
          </span>
        );
      }}
      MenuProps={{
        // (Under the select, its left edge on the select's: not over the app's sidebar.)
        anchorOrigin: { vertical: "bottom", horizontal: "left" },
        transformOrigin: { vertical: "top", horizontal: "left" },
        slotProps: { paper: { className: styles.viewMenu } },
      }}
    >
      {views.map((v) => (
        <MenuItem key={v.id} value={v.id} className={styles.viewItem}>
          <span className={styles.viewIcon}>{v.icon}</span>
          <span>
            <span className={styles.viewLabel}>{v.label}</span>
            {v.hint && <span className={styles.viewHint}>{v.hint}</span>}
          </span>
        </MenuItem>
      ))}
    </Select>
  );

  return (
    <div className={styles.outer}>
      <div className={styles.split}>
        <div className={styles.content}>
          <HighlightRows
            sourceId="highlights"
            entries={entries}
            resetKey={view}
            // (Under the toolbar and the filters: above them it moved them as it came and went, and a quick second click
            // on a pick was on the toolbar.)
            topNote={
              waiting || finding ? (
                <div className={styles.finding}>
                  <div className={styles.findingText}>
                    {looked && finding ? Messages.findingOf(looked.done, looked.total) : Messages.finding()}
                  </div>
                  <LinearProgress
                    variant={looked && finding ? "determinate" : "indeterminate"}
                    value={looked && looked.total ? (looked.done / looked.total) * 100 : 0}
                  />
                </div>
              ) : null
            }
            emptyNote={emptyNote}
            showDates={true}
            byDate={sort === "newest" && view !== "manual"}
            comboName={comboOfManyName}
            onShowInReplays={(path) => void showInReplays(path)}
            headerBelow={
              <FiltersPanel
                value={criteria}
                onChange={setCriteria}
                open={filterOpen && filterable}
                onOpen={setFilterOpen}
                count={waiting ? null : highlightCount}
                capped={filtering && filtered.found?.capped === true}
              />
            }
            headerExtra={
              <>
                {viewSelect}
                <ReplayPlayerSearch
                  value={tagged}
                  onChange={setTagged}
                  text={search}
                  onTextChange={setSearch}
                  placeholder={Messages.search()}
                  className={styles.search}
                />
                <div className={styles.fighter}>
                  <FighterPicker value={character} onChange={setCharacter} />
                </div>
                <FiltersButton value={criteria} open={filterOpen} onOpen={setFilterOpen} disabled={!filterable} />
                <Select
                  size="small"
                  value={sort}
                  onChange={(e) => setSort(e.target.value as Sort)}
                  className={styles.sort}
                  inputProps={{ "aria-label": Messages.sort() }}
                >
                  <MenuItem value="best">{Messages.bestFirst()}</MenuItem>
                  <MenuItem value="newest">{Messages.newestFirst()}</MenuItem>
                </Select>
              </>
            }
          />
        </div>
      </div>
    </div>
  );
});
