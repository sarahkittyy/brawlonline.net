// Settings > Mod Versions (docs/design/mod-versions.md): every game on this computer and every release of it kept
// here, what each takes, Remove / Download / Update, and Delete locally for a whole game. One row per release.
import FolderOpenOutlinedIcon from "@mui/icons-material/FolderOpenOutlined";
import SlowMotionVideoIcon from "@mui/icons-material/SlowMotionVideo";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import IconButton from "@mui/material/IconButton";
import LinearProgress from "@mui/material/LinearProgress";
import Tooltip from "@mui/material/Tooltip";
import Typography from "@mui/material/Typography";
import { clsx } from "clsx";
import { useState } from "react";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { ReplayBrowserMessages } from "@/pages/replays/replay_browser/replay_browser.messages";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";

import { ModVersionsMessages as Messages } from "./mod_versions.messages";
import styles from "./mod_versions.module.css";
import type { VersionGame, VersionRow } from "./mod_versions_model";
import { olderRows } from "./mod_versions_model";

export type ModVersionsViewProps = {
  games: VersionGame[];
  coversUrl: string | null;
  /** An action runs: the buttons wait. */
  busy: boolean;
  onRemove: (rows: VersionRow[]) => void;
  onDownload: (row: VersionRow) => void;
  /** Update, or carry on a download that did not finish. */
  onUpdate: (game: VersionGame) => void;
  onCancel: () => void;
  onDeleteGame: (game: VersionGame) => void;
  onOpenFolder: (game: VersionGame) => void;
};

type Confirm = { kind: "rows"; title: string; rows: VersionRow[] } | { kind: "game"; game: VersionGame } | null;

/** Sizes as the Games page and the system's file manager give them (1 GB = 1024 MB). */
const size = (bytes: number) => ModsMessages.megabytes(bytes);

const percent = (job: { done: number; total: number }) =>
  job.total > 0 ? Math.min(100, Math.floor((job.done * 100) / job.total)) : 0;

const date = (at: string) => {
  const d = new Date(at);
  return Number.isNaN(d.getTime())
    ? at
    : d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
};

/** A row's name: "Project+ v3.2.0" on Project+'s card, the release on a game's. */
const rowName = (game: VersionGame, row: VersionRow) => (game.pplus ? Messages.versionName(row.release) : row.release);

const fullName = (game: VersionGame, row: VersionRow) =>
  game.pplus ? Messages.versionName(row.release) : `${game.name} ${row.release}`;

const noteText = (game: VersionGame, row: VersionRow): string | null => {
  switch (row.note?.kind) {
    case "update":
      return Messages.keptOnUpdate(game.name, row.note.to, date(row.note.at));
    case "replay":
      return Messages.downloadedForReplay(date(row.note.at));
    default:
      return null;
  }
};

const artItem = (game: VersionGame): GameItem => ({
  key: game.key,
  name: game.name,
  pplus: game.pplus,
  ...(game.entry ? { entry: game.entry } : {}),
  inQueue: 0,
  inGame: 0,
  starred: false,
  lastPlayed: 0,
});

const ReplayCount = ({ n }: { n: number }) => (
  <Tooltip title={Messages.replaysTooltip(n.toLocaleString())}>
    <span className={styles.replays} data-testid="replay-count">
      <SlowMotionVideoIcon style={{ fontSize: 15 }} />
      {n.toLocaleString()}
    </span>
  </Tooltip>
);

/** A line of a confirmation: what goes, its replays, its size (data only). */
const Line = ({ name, row }: { name: string; row: VersionRow }) => (
  <>
    <div className={styles.line}>
      <span className={styles.lineName}>{name}</span>
      {row.replays != null && <ReplayCount n={row.replays} />}
      {row.bytes != null && <span className={styles.size}>{size(row.bytes)}</span>}
    </div>
    {row.asidePaths?.map((p) => (
      <div key={p} className={styles.note}>
        {p}
      </div>
    ))}
  </>
);

export const ModVersionsView = ({
  games,
  coversUrl,
  busy,
  onRemove,
  onDownload,
  onUpdate,
  onCancel,
  onDeleteGame,
  onOpenFolder,
}: ModVersionsViewProps) => {
  const [confirm, setConfirm] = useState<Confirm>(null);
  const total = games.reduce((n, g) => n + g.bytes, 0);
  const older = olderRows(games);
  const olderBytes = older.reduce((n, r) => n + (r.bytes ?? 0), 0);
  const gameOf = (row: VersionRow) => games.find((g) => g.rows.includes(row))!;

  const renderAction = (game: VersionGame, row: VersionRow) => {
    if (row.job) {
      return (
        <Button variant="outlined" size="small" color="secondary" onClick={onCancel}>
          {AddonsSettingsMessages.cancel()}
        </Button>
      );
    }
    switch (row.action.kind) {
      case "remove":
        return (
          <Button
            variant="outlined"
            size="small"
            disabled={busy}
            onClick={() =>
              setConfirm({ kind: "rows", title: ModsMessages.deleteGameTitle(fullName(game, row)), rows: [row] })
            }
          >
            {Messages.removeVersion()}
          </Button>
        );
      case "download":
        return (
          <Button variant="contained" size="small" disabled={busy} onClick={() => onDownload(row)}>
            {Messages.getVersion()}
          </Button>
        );
      case "update":
        return (
          <Button variant="contained" size="small" disabled={busy} onClick={() => onUpdate(game)}>
            {PlayButtonMessages.update()}
          </Button>
        );
      case "resume":
        return (
          <Button variant="contained" size="small" disabled={busy} onClick={() => onUpdate(game)}>
            {ModsMessages.download()}
          </Button>
        );
      default:
        return null;
    }
  };

  const renderRow = (game: VersionGame, row: VersionRow) => {
    const note = noteText(game, row);
    return (
      <div
        key={row.key}
        className={clsx(styles.row, (row.forReplays || row.asidePaths) && styles.rowKept)}
        data-testid="version-row"
      >
        <div className={styles.rowMain}>
          <div className={styles.rowLine}>
            <span className={styles.release}>{rowName(game, row)}</span>
            {row.latest && (
              <span className={clsx(styles.tag, styles.tagLatest)}>{AddonsSettingsMessages.latest()}</span>
            )}
            {row.installed && (
              <span className={clsx(styles.tag, styles.tagPlain)}>{AddonsSettingsMessages.installed()}</span>
            )}
            {row.forReplays && (
              <span className={clsx(styles.tag, styles.tagReplays)}>
                <SlowMotionVideoIcon style={{ fontSize: 14 }} />
                {Messages.forReplays()}
              </span>
            )}
            {row.replays != null && <ReplayCount n={row.replays} />}
          </div>
          {note && <div className={styles.note}>{note}</div>}
          {row.job && (
            <div className={styles.progress}>
              <LinearProgress
                variant={row.job.total > 0 ? "determinate" : "indeterminate"}
                value={row.job.total > 0 ? Math.min(100, (row.job.done / row.job.total) * 100) : undefined}
              />
              <div className={styles.note}>
                {row.job.phase === "check"
                  ? ModsMessages.checking(percent(row.job))
                  : row.job.phase === "unpack"
                  ? ModsMessages.unpacking(percent(row.job))
                  : ModsMessages.downloadingGame(
                      ModsMessages.megabytes(row.job.done),
                      ModsMessages.megabytes(row.job.total),
                    )}
              </div>
            </div>
          )}
        </div>
        <span className={styles.size}>
          {row.bytes != null
            ? size(row.bytes)
            : row.action.kind === "unsupported"
            ? Messages.versionUnsupported()
            : row.job
            ? ""
            : Messages.versionNotDownloaded()}
        </span>
        <div className={styles.actions}>{renderAction(game, row)}</div>
      </div>
    );
  };

  return (
    <div>
      <div className={styles.head}>
        <div className={styles.headText}>
          <Typography variant="subtitle1">{Messages.title()}</Typography>
          <Typography variant="caption" style={{ opacity: 0.7 }}>
            {ReplayBrowserMessages.totalSize(size(total))}
          </Typography>
        </div>
        {older.length > 0 && (
          <Button
            variant="outlined"
            size="small"
            disabled={busy}
            startIcon={<SlowMotionVideoIcon />}
            onClick={() => setConfirm({ kind: "rows", title: Messages.removeOlder(size(olderBytes)), rows: older })}
          >
            {Messages.removeOlder(size(olderBytes))}
          </Button>
        )}
      </div>
      {games.map((game) => (
        <div key={game.key} className={styles.card} data-testid="version-game">
          <div className={styles.cardHead}>
            <GameArt item={artItem(game)} coversUrl={coversUrl} size={40} />
            <div className={styles.cardTitle}>
              <div className={styles.nameLine}>
                <span className={styles.name}>{game.name}</span>
                {/* (none: Project+ removed with nothing older kept; the size would say 1 MB) */}
                {game.bytes > 0 && <span className={styles.muted}>{size(game.bytes)}</span>}
              </div>
              {game.pplus && (
                <div className={styles.note}>{Messages.olderVersionsDescription(game.rows[0]?.release ?? "")}</div>
              )}
            </div>
            {!game.pplus && (
              <Tooltip title={ModsMessages.openGameFolder()}>
                <IconButton size="small" onClick={() => onOpenFolder(game)}>
                  <FolderOpenOutlinedIcon fontSize="small" />
                </IconButton>
              </Tooltip>
            )}
            {game.deletable && (
              <Button
                variant="outlined"
                size="small"
                disabled={busy}
                onClick={() => setConfirm({ kind: "game", game })}
              >
                {ModsMessages.deleteLocally()}
              </Button>
            )}
          </div>
          {game.rows.map((row) => renderRow(game, row))}
        </div>
      ))}

      {/* Delete locally: the Games page's "Delete X?" No / Yes, what goes listed as data. */}
      <Dialog open={confirm?.kind === "game"} onClose={() => setConfirm(null)} maxWidth="xs" fullWidth={true}>
        {confirm?.kind === "game" && (
          <>
            <DialogTitle>{ModsMessages.deleteGameTitle(confirm.game.name)}</DialogTitle>
            <DialogContent>
              {confirm.game.rows
                .filter((r) => r.bytes != null)
                .map((r) => (
                  <Line key={r.key} name={r.release} row={r} />
                ))}
            </DialogContent>
            <DialogActions>
              <Button onClick={() => setConfirm(null)}>{ModsMessages.no()}</Button>
              <Button
                variant="contained"
                onClick={() => {
                  setConfirm(null);
                  onDeleteGame(confirm.game);
                }}
              >
                {ModsMessages.yes()}
              </Button>
            </DialogActions>
          </>
        )}
      </Dialog>
      {/* A release's Remove, and Remove older versions: the same, listing every release that goes. */}
      <Dialog open={confirm?.kind === "rows"} onClose={() => setConfirm(null)} maxWidth="xs" fullWidth={true}>
        {confirm?.kind === "rows" && (
          <>
            <DialogTitle>{confirm.title}</DialogTitle>
            <DialogContent>
              {confirm.rows.map((r) => (
                <Line key={r.key} name={fullName(gameOf(r), r)} row={r} />
              ))}
            </DialogContent>
            <DialogActions>
              <Button onClick={() => setConfirm(null)}>{ModsMessages.no()}</Button>
              <Button
                variant="contained"
                onClick={() => {
                  setConfirm(null);
                  onRemove(confirm.rows);
                }}
              >
                {ModsMessages.yes()}
              </Button>
            </DialogActions>
          </>
        )}
      </Dialog>
    </div>
  );
};
