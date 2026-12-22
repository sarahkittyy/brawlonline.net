/**
 * Starred replays (Replays > Favorites): kept in the settings (`favoriteReplays`) by path, as the starred highlights
 * are (the multiview's files are "Game 1.brep" in every folder, so a name is not enough). A set is starred when any of
 * its games is.
 */
import StarIcon from "@mui/icons-material/Star";
import StarBorderIcon from "@mui/icons-material/StarBorder";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { FileResult } from "@replays/types";
import { clsx } from "clsx";

import { useSettings } from "@/lib/hooks/use_settings";
import { HighlightListMessages } from "@/pages/replays/replay_file_stats/highlights/highlight_list.messages";

import styles from "./favorite_replays.module.css";

/** The starred paths with these starred too, or with none of these. */
export function withStar(favorites: readonly string[], paths: readonly string[], starred: boolean): string[] {
  const these = new Set(paths);
  const others = favorites.filter((path) => !these.has(path));
  return starred ? [...others, ...these] : others;
}

/** A path's file name (a backslash is only a separator on Windows, whose paths don't start with a slash). */
export const fileNameOf = (path: string): string => path.split(path.startsWith("/") ? "/" : /[\\/]/).pop() ?? path;

const setStarred = (paths: readonly string[], starred: boolean) => {
  // (From the store, put there at once: a second star before the first is saved keeps both.)
  const value = withStar(useSettings.getState().settings.favoriteReplays, paths, starred);
  useSettings.getState().applyUpdates([{ key: "favoriteReplays", value }]);
  void window.launcher.settings.updateSettings([{ key: "favoriteReplays", value }]);
};

/** The star of a game, or of a set (its games): hollow, gold once starred. */
export const FavoriteStar = ({ games, fontSize }: { games: readonly FileResult[]; fontSize?: "small" }) => {
  const starred = useSettings((store) => games.some((g) => store.settings.favoriteReplays.includes(g.fullPath)));
  const label = starred ? HighlightListMessages.unfavorite() : HighlightListMessages.favorite();
  const Icon = starred ? StarIcon : StarBorderIcon;
  return (
    <Tooltip title={label}>
      <IconButton
        size="small"
        className={clsx(starred && styles.starred)}
        aria-label={label}
        aria-pressed={starred}
        onClick={() =>
          setStarred(
            games.map((g) => g.fullPath),
            !starred,
          )
        }
      >
        <Icon fontSize={fontSize} />
      </IconButton>
    </Tooltip>
  );
};
