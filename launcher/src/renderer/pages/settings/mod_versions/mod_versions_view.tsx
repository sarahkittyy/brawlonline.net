// Settings > Mod Versions (docs/design/mod-versions.md): every game on this computer and every release of it kept
// here, what each takes, Remove / Download / Update, and Delete locally for a whole game. One row per release.
import FolderOpenOutlinedIcon from "@mui/icons-material/FolderOpenOutlined";
import SlowMotionVideoIcon from "@mui/icons-material/SlowMotionVideo";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import LinearProgress from "@mui/material/LinearProgress";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useState } from "react";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { ReplayBrowserMessages } from "@/pages/replays/replay_browser/replay_browser.messages";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";

import { SettingButton, SettingSearchItem } from "../settings_kit";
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
      return <SettingButton onClick={onCancel}>{AddonsSettingsMessages.cancel()}</SettingButton>;
    }
    switch (row.action.kind) {
      case "remove":
        return (
          <SettingButton
            disabled={busy}
            onClick={() =>
              setConfirm({ kind: "rows", title: ModsMessages.deleteGameTitle(fullName(game, row)), rows: [row] })
            }
          >
            {Messages.removeVersion()}
          </SettingButton>
        );
      case "download":
        return (
          <SettingButton kind="main" disabled={busy} onClick={() => onDownload(row)}>
            {Messages.getVersion()}
          </SettingButton>
        );
      case "update":
        return (
          <SettingButton kind="main" disabled={busy} onClick={() => onUpdate(game)}>
            {PlayButtonMessages.update()}
          </SettingButton>
        );
      case "resume":
        return (
          <SettingButton kind="main" disabled={busy} onClick={() => onUpdate(game)}>
            {ModsMessages.download()}
          </SettingButton>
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
      {/* (The page's name is the section's, over this.) */}
      <SettingSearchItem className={styles.head}>
        <span className={styles.headText}>{ReplayBrowserMessages.totalSize(size(total))}</span>
        {older.length > 0 && (
          <SettingButton
            disabled={busy}
            startIcon={<SlowMotionVideoIcon />}
            onClick={() => setConfirm({ kind: "rows", title: Messages.removeOlder(size(olderBytes)), rows: older })}
          >
            {Messages.removeOlder(size(olderBytes))}
          </SettingButton>
        )}
      </SettingSearchItem>
      {games.map((game) => (
        <SettingSearchItem key={game.key} className={styles.card} testId="version-game">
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
                <SettingButton
                  kind="quiet"
                  iconOnly={true}
                  aria-label={ModsMessages.openGameFolder()}
                  onClick={() => onOpenFolder(game)}
                >
                  <FolderOpenOutlinedIcon />
                </SettingButton>
              </Tooltip>
            )}
            {game.deletable && (
              <SettingButton kind="danger" disabled={busy} onClick={() => setConfirm({ kind: "game", game })}>
                {ModsMessages.deleteLocally()}
              </SettingButton>
            )}
          </div>
          {game.rows.map((row) => renderRow(game, row))}
        </SettingSearchItem>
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
