// Settings > Mod Versions: reads what is on this computer from main (Project+'s releases and cards put aside, the
// catalog games and their kept releases, the replay index's counts) and runs the page's actions.
import type { GameOnDisk } from "@dolphin/games/types";
import type { ReplayVersionCount } from "@replays/types";
import log from "electron-log";
import React, { useCallback, useEffect, useMemo, useState } from "react";

import {
  cancelGameDownload,
  installGame,
  installGameRelease,
  openGameFolder,
  refreshGames,
  removeGame,
  removeGameRelease,
  useGames,
  watchGames,
} from "@/lib/games/use_games";
import { useToasts } from "@/lib/hooks/use_toasts";
import { refreshPPlusVersions, usePPlusVersions } from "@/lib/pplus/use_pplus_versions";
import { ensureReplayRelease } from "@/lib/pplus/with_replay_version";

import type { VersionGame, VersionRow } from "./mod_versions_model";
import { buildVersionGames } from "./mod_versions_model";
import { ModVersionsView } from "./mod_versions_view";

export const ModVersionsPage = React.memo(function ModVersionsPage() {
  const pplus = usePPlusVersions();
  const games = useGames((s) => s.state);
  const [disk, setDisk] = useState<GameOnDisk[] | null>(null);
  const [counts, setCounts] = useState<ReplayVersionCount[] | null>(null);
  const [busy, setBusy] = useState(false);
  const { showError } = useToasts();

  const readDisk = useCallback(() => {
    void window.electron.games
      .onDisk()
      .then(setDisk)
      .catch((err) => log.warn(err));
  }, []);

  useEffect(() => {
    watchGames();
    void refreshGames(false);
    void refreshPPlusVersions();
    readDisk();
    void window.electron.replays
      .versionCounts()
      .then(setCounts)
      .catch((err) => log.warn(err));
  }, [readDisk]);

  // A download that ends (or starts a game's first files) changes what is here.
  const jobKey = games?.job ? `${games.job.id}|${games.job.release ?? ""}` : "";
  useEffect(() => {
    if (!jobKey) {
      readDisk();
    }
  }, [jobKey, readDisk]);

  const list = useMemo(
    () =>
      buildVersionGames({
        pplus: pplus.loaded && pplus.current ? { ...pplus, current: pplus.current } : null,
        disk,
        games,
        counts,
      }),
    [pplus, disk, games, counts],
  );

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await fn();
    } catch (err) {
      showError(err);
    } finally {
      setBusy(false);
      readDisk();
      void refreshPPlusVersions();
    }
  };

  const removeRows = (rows: VersionRow[]) =>
    void run(async () => {
      for (const row of rows) {
        if (row.target.kind === "pplus" && row.target.own) {
          await window.electron.dolphin.removeProjectPlus();
        } else if (row.target.kind === "pplus") {
          await window.electron.dolphin.removePPlusRelease(row.target.release);
        } else {
          await removeGameRelease(row.target.id, row.target.release);
        }
      }
    });

  const download = (row: VersionRow) =>
    void run(async () => {
      const target = row.target;
      if (target.kind === "pplus" && target.own) {
        // (its progress shows on the Play button, as at start-up)
        await window.electron.dolphin.getProjectPlus();
      } else if (target.kind === "pplus") {
        const state = pplus.states.find((s) => s.release === target.release);
        if (pplus.current) {
          await ensureReplayRelease(
            { release: target.release, current: pplus.current, downloadBytes: state?.downloadBytes ?? 0 },
            "play",
            "download",
          );
        }
      } else {
        // (installGameRelease shows its own failure)
        await installGameRelease(target.id, target.release, "download");
      }
    });

  const update = (game: VersionGame) => game.id && void run(() => installGame(game.id!));

  const deleteGame = (game: VersionGame) => game.id && void run(() => removeGame(game.id!));

  const openFolder = (game: VersionGame) =>
    game.id && void openGameFolder(game.id).catch((err: unknown) => showError(err));

  return (
    <ModVersionsView
      games={list}
      coversUrl={games?.coversUrl ?? null}
      busy={busy}
      onRemove={removeRows}
      onDownload={download}
      onUpdate={update}
      onCancel={cancelGameDownload}
      onDeleteGame={deleteGame}
      onOpenFolder={openFolder}
    />
  );
});
