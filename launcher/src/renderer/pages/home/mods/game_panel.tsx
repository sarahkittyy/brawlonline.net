import type { GameJob } from "@dolphin/games/types";
import { gameDownloadBytes } from "@dolphin/games/types";
import EditOutlinedIcon from "@mui/icons-material/EditOutlined";
import ErrorOutlineRoundedIcon from "@mui/icons-material/ErrorOutlineRounded";
import FileDownloadOutlinedIcon from "@mui/icons-material/FileDownloadOutlined";
import StarBorderRoundedIcon from "@mui/icons-material/StarBorderRounded";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import LinearProgress from "@mui/material/LinearProgress";
import Tooltip from "@mui/material/Tooltip";

import { ShellMessages } from "@/app/shell/shell.messages";
import { PlayButtonsMessages } from "@/pages/home/play_buttons/play_buttons.messages";

import { CodesButton, hasRoomCodes } from "./codes_dialog";
import { GameArt } from "./game_art";
import type { GameItem } from "./game_items";
import { needsDownload } from "./game_items";
import styles from "./games.module.css";
import { ModsMessages as Messages } from "./mods.messages";

export type GamePanelProps = {
  /** The picked game; null while there is none to pick. */
  item: GameItem | null;
  coversUrl: string | null;
  /** The download running for this game. */
  job: GameJob | null;
  /** Why this game's last download stopped. */
  error: string | null;
  /** The game being checked (its files hashed): the share done, null while not known; undefined when not. */
  hashProgress?: number | null;
  /** Play, or the rooms' Create room, is starting Dolphin; or Download is starting the game's download. */
  starting: "play" | "create" | "download" | null;
  /** Dolphin runs a room, or something is starting: Play cannot be clicked. */
  disabled: boolean;
  onPlay: () => void;
  /** Download, in Play's place for a catalog game not on this computer: its download alone, no search after. */
  onDownload: () => void;
  onCancelDownload: () => void;
  onStar: () => void;
  /** The game's edit window (a game on this computer). */
  onEdit?: () => void;
  onCodes?: () => void;
};

/**
 * The picked game (docs/design/play-anything.md): its picture, name and release, and Play: a search of its public
 * rooms, Project+'s too (not Unranked: Sarah's board, 2026-12-02). Create room is in the public rooms' bar, as
 * Home's: beside Play the two took the panel's whole line with the games sidebar open at the window's usual size
 * (Sarah's board, 2026-12-02). Under Play,
 * what a search would meet ("1 in queue · 6 in game": Sarah's board, 2026-12-02, "i like the queue counts rather
 * than an eta"), or what Play downloads first for a game that is not on this computer. While it downloads: the bar,
 * how far it is, and Cancel; Play goes on by itself when the download is whole. A catalog game not on this computer
 * has Download in Play's place (a player's suggestion on Sarah's board, 2026-12-03: "a Download button instead of a
 * Play button when the game in Other Games isn't installed"): the download alone, then Play.
 */
export const GamePanel = (props: GamePanelProps) => {
  const { item, job } = props;
  if (!item) {
    return (
      <section className={styles.panel} data-testid="game-panel">
        <span className={styles.panelEmpty}>{Messages.noBuilds()}</span>
      </section>
    );
  }
  const get = needsDownload(item);
  const build = item.build;
  const hashing = props.hashProgress !== undefined;
  const off = props.disabled || job !== null;
  const download = get === "install";
  const spinning = props.starting === (download ? "download" : "play");
  return (
    <section className={styles.panel} data-testid="game-panel" data-game={item.key}>
      <GameArt item={item} coversUrl={props.coversUrl} size={64} markOwn={true} />
      <div className={styles.panelMain}>
        <div className={styles.panelName}>{item.name}</div>
        {job ? (
          <div className={styles.progress} data-testid="game-download">
            <LinearProgress variant="determinate" value={job.total > 0 ? (job.done * 100) / job.total : 0} />
            <div className={styles.progressLine}>
              {job.phase === "check"
                ? Messages.checking(job.total > 0 ? Math.floor((job.done * 100) / job.total) : 0)
                : job.phase === "unpack"
                ? Messages.unpacking(job.total > 0 ? Math.floor((job.done * 100) / job.total) : 0)
                : Messages.downloadingGame(Messages.megabytes(job.done), Messages.megabytes(job.total))}
              <Button size="small" color="inherit" onClick={props.onCancelDownload}>
                {Messages.cancel()}
              </Button>
            </div>
          </div>
        ) : hashing ? (
          <div className={styles.progress}>
            <LinearProgress
              variant={props.hashProgress === null ? "indeterminate" : "determinate"}
              value={(props.hashProgress ?? 0) * 100}
            />
            <div className={styles.progressLine}>
              {props.hashProgress === null
                ? Messages.checkingDisc()
                : Messages.checking(Math.floor((props.hashProgress ?? 0) * 100))}
            </div>
          </div>
        ) : (
          <div className={styles.panelSub}>
            {item.release}
            {item.tagline && <span className={styles.tagline}>{item.tagline}</span>}
            {build && props.onCodes && hasRoomCodes(build) && (
              <CodesButton names={(build.codes?.on ?? []).map((c) => c.name)} onClick={props.onCodes} />
            )}
            <span className={styles.panelTools}>
              <IconButton
                size="small"
                aria-pressed={item.starred}
                onClick={props.onStar}
                data-testid="panel-star"
                sx={item.starred ? { color: "#f0c24a !important" } : undefined}
              >
                {item.starred ? (
                  <StarRoundedIcon sx={{ fontSize: 18 }} />
                ) : (
                  <StarBorderRoundedIcon sx={{ fontSize: 18 }} />
                )}
              </IconButton>
              {build && props.onEdit && (
                <Tooltip title={build.builtIn ? Messages.editBuiltInTooltip() : Messages.editTooltip()}>
                  <IconButton size="small" aria-label={Messages.edit()} onClick={props.onEdit} disabled={off}>
                    <EditOutlinedIcon sx={{ fontSize: 17 }} />
                  </IconButton>
                </Tooltip>
              )}
            </span>
          </div>
        )}
        {item.missing && !job && !props.error && (
          <div className={styles.panelError} data-testid="game-missing">
            <ErrorOutlineRoundedIcon className={styles.missingIcon} />
            {Messages.gameFilesMissing()}
          </div>
        )}
        {props.error && !job && <div className={styles.panelError}>{props.error}</div>}
      </div>
      <div className={styles.panelActions} data-panel-actions="">
        <div className={styles.playSlot}>
          <Button
            variant="contained"
            color="primary"
            disableElevation={true}
            className={styles.play}
            disabled={off || hashing}
            onClick={download ? props.onDownload : props.onPlay}
            data-testid={download ? "game-download-button" : "game-play"}
          >
            <span style={{ visibility: spinning ? "hidden" : undefined }}>
              {download ? Messages.download() : ShellMessages.play()}
            </span>
            {spinning && <CircularProgress color="inherit" size={16} className={styles.playSpinner} />}
          </Button>
          <span className={styles.status} data-testid="game-status">
            {get === "install" && item.entry ? (
              <>
                <FileDownloadOutlinedIcon />
                {Messages.megabytes(gameDownloadBytes(item.entry.game))}
              </>
            ) : (
              <>
                {get === "update" && <FileDownloadOutlinedIcon />}
                {`${PlayButtonsMessages.inQueue(item.inQueue)} · ${PlayButtonsMessages.inGame(item.inGame)}`}
              </>
            )}
          </span>
        </div>
      </div>
    </section>
  );
};
