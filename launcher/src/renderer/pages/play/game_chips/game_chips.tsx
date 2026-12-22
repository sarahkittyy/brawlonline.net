import { withoutIpcPrefix } from "@common/disk_space";
import { gameDownloadBytes } from "@dolphin/games/types";
import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import ExpandMoreRoundedIcon from "@mui/icons-material/ExpandMoreRounded";
import { clsx } from "clsx";
import React, { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import { usePlay } from "@/lib/dolphin/use_play";
import { installGame, refreshGames, removeGame, useGames } from "@/lib/games/use_games";
import { chipPlayers, onlineGameOf } from "@/lib/home_games/home_game";
import {
  chipOrderKey,
  inSavedOrder,
  lineChips,
  orderAfterMove,
  tickedAfter,
  useGameChips,
} from "@/lib/home_games/use_game_chips";
import type { HomeGames } from "@/lib/home_games/use_home_games";
import { featuredByDefault } from "@/lib/home_games/use_library";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useRoomList } from "@/lib/social/use_room_list";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { needsDownload } from "@/pages/home/mods/game_items";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";
import { useServices } from "@/services";

import type { ChipMenuAt } from "./game_chip_menu";
import { GameChipMenu } from "./game_chip_menu";
import type { ChipDownload } from "./game_chips_view";
import { GameChipsView } from "./game_chips_view";
import submenuStyles from "./game_submenu.module.css";

/**
 * How often Home reads the catalog again while it is open, so a change of the catalog's `home` (the featured games)
 * reaches launchers without a restart. The catalog is a small file; the Rust launcher asks for it only if it changed (an
 * ETag) and the page draws nothing again when it didn't.
 */
const HOME_CATALOG_REFRESH_MS = 5 * 60_000;

/**
 * Home's game chips (docs/design/every-game.md §1.1): the catalog's `home` games for everyone, the featured ones on
 * the line by default, "+N more" at its end for the rest and the ones that do not fit, which opens Customize (put a
 * game on the line or off it, drag the order, Reset to default, Games). A click ticks or unticks a chip (one stays
 * ticked); a game not on this computer asks "Download?" first, and its download ticks its chip.
 * A right click: Play offline, and Delete locally (Remove for a game the player added), as the Games page's sidebar.
 * The player drags the chips into the order they like (kept on this computer); ticking one does not move it.
 */
export const GameChips = React.memo(function GameChips({ home }: { home: HomeGames }) {
  const setTicked = useGameChips((s) => s.setTicked);
  const order = useGameChips((s) => s.order);
  const setOrder = useGameChips((s) => s.setOrder);
  const on = useGameChips((s) => s.on);
  const off = useGameChips((s) => s.off);
  const setOnLine = useGameChips((s) => s.setOnLine);
  const resetLine = useGameChips((s) => s.resetLine);
  const seen = useGameChips((s) => s.seen);
  const setSeen = useGameChips((s) => s.setSeen);
  const navigate = useNavigate();
  const downloads = useChipDownloads(home.library.items);
  const keys = home.chips.map((c) => c.item.key);
  const { uid, query } = useRoomList();
  const list = uid && !query.isError ? query.data : undefined;
  const homeList = home.library.home;
  useEffect(() => {
    const timer = setInterval(() => void refreshGames(true), HOME_CATALOG_REFRESH_MS);
    return () => clearInterval(timer);
  }, []);
  // In the order the player dragged them into; ticking one does not move it. Each with its Play rows' players:
  // Unranked, Ranked and 2v2, searching and in a match (board card, 2026-12-09: the chips counted whole-machine
  // lobbies alone, so a game with players in its rows had none on its chip).
  const all = useMemo(
    () => inSavedOrder(home.chips, order).map((c) => ({ ...c, players: chipPlayers(c.item, list) })),
    [home.chips, order, list],
  );
  const { line, rest } = useMemo(
    () => lineChips(all, home.ticked, { on, off }, (item) => featuredByDefault(homeList, item)),
    [all, home.ticked, on, off, homeList],
  );
  const allOrder = all.map((c) => chipOrderKey(c.item));
  // Nothing is new on a computer that never opened Customize (the chips it has now are its first).
  useEffect(() => {
    if (seen === null && allOrder.length > 1) {
      setSeen(allOrder);
    }
  }, [seen, allOrder.join("\n"), setSeen]); // eslint-disable-line react-hooks/exhaustive-deps
  const newKeys = seen === null ? [] : all.filter((c) => !seen.includes(chipOrderKey(c.item))).map((c) => c.item.key);
  const moved = (next: string[]) => {
    const byKey = new Map(all.map((c) => [c.item.key, c.item]));
    const ordered = next
      .map((k) => byKey.get(k))
      .filter((i): i is GameItem => !!i)
      .map(chipOrderKey);
    setOrder(orderAfterMove(allOrder, ordered));
  };
  const toggleLine = (item: GameItem) => {
    const onLine = line.some((c) => c.item.key === item.key);
    if (onLine && home.ticked.includes(item.key)) {
      // Taken off the line, it is no longer ticked (the one ticked chip can't be: Customize locks its box).
      if (home.ticked.length === 1) {
        return;
      }
      setTicked(home.ticked.filter((k) => k !== item.key));
    }
    setOnLine(chipOrderKey(item), !onLine, featuredByDefault(homeList, item));
  };
  const [menu, setMenu] = useState<ChipMenuAt | null>(null);
  const [submenuOpen, setSubmenuOpen] = useState(false);
  const [controllerMode] = useSettingsControllerMode();
  const play = usePlay();
  const { game: online, setGame } = useOnlineGame();
  const { modsService } = useServices();
  const { showError } = useToasts();
  const failed = (err: unknown) => showError(withoutIpcPrefix(err instanceof Error ? err.message : String(err)));
  /**
   * A plugin game (Project+ and the mods of it: every chip) plays offline here, as Play does with no account checks:
   * Project+ on its own card and save, a mod on its card through P+'s online flow (downloaded first when it is not
   * here), each in EmissaryRecomp when Settings > Game plays Project+ there. The client switches to the game first
   * when it is on another (which build Play starts, as a Play row's search in one of several ticked games does); the
   * ticked chips stay as they are, since they are Home's filter, not the game played offline. A machine game (no chip
   * is one) plays offline on the Games page, as Home's Launch of one.
   */
  const playOffline = async (item: GameItem) => {
    const game = onlineGameOf(item)?.id;
    if (!game) {
      const state: OtherGamesLocationState = { game: item.key, play: "offline" };
      navigate(OTHER_GAMES_PATH, { state });
      return;
    }
    if (online.id !== game) {
      await setGame(game);
    }
    await play({ offlineOnly: true, bootGame: true });
  };
  const download = (item: GameItem) => {
    const id = item.entry?.game.id;
    if (!id) {
      return;
    }
    // Ticked beside the others: its download shows on its chip.
    if (!home.ticked.includes(item.key)) {
      setTicked(tickedAfter(keys, home.ticked, item.key));
    }
    void installGame(id);
  };
  useEffect(() => {
    if (!submenuOpen) {
      return;
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setSubmenuOpen(false);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [submenuOpen]);

  // Filter the controller-mode multiqueue submenu to games installed in the user's Games library
  // (plus any active downloads) instead of listing all downloadable catalog mods.
  const installedGames = useMemo(
    () =>
      all.filter((g) => {
        const dl = downloads[g.item.key];
        if (dl?.kind === "needed") {
          return false;
        }
        return (
          g.item.pplus || (g.item.build != null && !g.item.missing) || dl?.kind === "running" || dl?.kind === "queued"
        );
      }),
    [all, downloads],
  );

  const selectedGames = installedGames.filter((c) => home.ticked.includes(c.item.key));
  const summaryLabel =
    selectedGames.length === 0
      ? "Select Games"
      : selectedGames.length === 1
      ? selectedGames[0].label
      : `${selectedGames[0].label} +${selectedGames.length - 1}`;

  if (controllerMode) {
    return (
      <div className={submenuStyles.triggerRow}>
        <button
          type="button"
          className={submenuStyles.trigger}
          aria-haspopup="dialog"
          aria-expanded={submenuOpen}
          onClick={() => setSubmenuOpen(true)}
          data-testid="game-submenu-trigger"
        >
          <span className={submenuStyles.thumbs}>
            {selectedGames.slice(0, 3).map((g) => (
              <span key={g.item.key} className={submenuStyles.thumb}>
                <GameArt item={g.item} coversUrl={home.library.coversUrl} size={22} />
              </span>
            ))}
          </span>
          <span>{summaryLabel}</span>
          <span className={submenuStyles.count}>{installedGames.length}</span>
          <ExpandMoreRoundedIcon style={{ fontSize: 18, opacity: 0.75 }} />
        </button>
        {submenuOpen && (
          <div className={submenuStyles.backdrop} role="presentation" onClick={() => setSubmenuOpen(false)}>
            <div
              className={submenuStyles.sheet}
              role="dialog"
              aria-modal="true"
              aria-label="Games"
              onClick={(e) => e.stopPropagation()}
            >
              <div className={submenuStyles.sheetHead}>
                <div>
                  <h2 className={submenuStyles.sheetTitle}>Games</h2>
                  <p className={submenuStyles.sheetSub}>Installed games included in Play queues</p>
                </div>
                <button
                  type="button"
                  className={clsx(submenuStyles.footBtn, submenuStyles.footBtnPrimary)}
                  onClick={() => setSubmenuOpen(false)}
                >
                  Done
                </button>
              </div>
              <div className={submenuStyles.grid}>
                {installedGames.map((g) => {
                  const on = home.ticked.includes(g.item.key);
                  const dl = downloads[g.item.key];
                  return (
                    <button
                      key={g.item.key}
                      type="button"
                      className={clsx(submenuStyles.tile, on && submenuStyles.tileOn)}
                      onClick={() => {
                        setTicked(tickedAfter(keys, home.ticked, g.item.key));
                      }}
                    >
                      <span className={submenuStyles.tileMain}>
                        <span className={submenuStyles.tileArt}>
                          <GameArt item={g.item} coversUrl={home.library.coversUrl} size={36} />
                        </span>
                        <span className={submenuStyles.tileText}>
                          <div className={submenuStyles.tileName}>{g.label}</div>
                          <div className={submenuStyles.tileMeta}>
                            {dl?.kind === "running"
                              ? `Downloading ${Math.floor(dl.fill * 100)}%`
                              : dl?.kind === "queued"
                              ? "Queued"
                              : `${g.players ?? 0} online`}
                          </div>
                        </span>
                      </span>
                      <span className={clsx(submenuStyles.check, on && submenuStyles.checkOn)}>
                        {on && <CheckRoundedIcon style={{ fontSize: 15 }} />}
                      </span>
                    </button>
                  );
                })}
              </div>
              <div className={submenuStyles.sheetFoot}>
                <button
                  type="button"
                  className={submenuStyles.footBtn}
                  onClick={() => {
                    setSubmenuOpen(false);
                    navigate(OTHER_GAMES_PATH);
                  }}
                >
                  Browse All Games
                </button>
                <span className={submenuStyles.sheetSub}>A: Toggle · B: Close</span>
              </div>
            </div>
          </div>
        )}
      </div>
    );
  }

  return (
    <>
      <GameChipsView
        chips={line}
        rest={rest}
        ticked={home.ticked}
        coversUrl={home.library.coversUrl}
        downloads={downloads}
        newKeys={newKeys}
        onTick={(key) => setTicked(tickedAfter(keys, home.ticked, key))}
        onReorder={moved}
        onDownload={download}
        onChipMenu={(item, x, y) => setMenu({ item, x, y })}
        onToggleLine={toggleLine}
        onCustomize={() => setSeen([...new Set([...(seen ?? []), ...allOrder])])}
        onResetLine={resetLine}
        onOpenGames={() => navigate(OTHER_GAMES_PATH)}
      />
      <GameChipMenu
        at={menu}
        onClose={() => setMenu(null)}
        onPlayOffline={(item) => void playOffline(item).catch(failed)}
        offlineDisabled={(item) => {
          const dl = downloads[item.key];
          return dl?.kind === "running" || dl?.kind === "queued";
        }}
        onDelete={(item) => item.build?.catalogId && void removeGame(item.build.catalogId).catch(failed)}
        onRemove={(item) => item.build && void modsService.removeBuild(item.build.id).catch(failed)}
      />
    </>
  );
});

/**
 * Each catalog game of the library whose files are not here and whole: downloading (main's job), waiting its turn
 * (main runs one download at a time), or to download (not on this computer, gone, or an older release).
 */
export function useChipDownloads(items: readonly GameItem[]): Record<string, ChipDownload> {
  const job = useGames((s) => s.state?.job ?? null);
  const queued = useGames((s) => s.state?.queued);
  return useMemo(() => {
    const out: Record<string, ChipDownload> = {};
    for (const item of items) {
      const id = item.entry?.game.id;
      if (!id) {
        continue;
      }
      if (job?.id === id) {
        // Each phase fills it in turn (checking the card here, then the download), as the sidebar's button does.
        out[item.key] = { kind: "running", fill: job.total > 0 ? Math.min(1, job.done / job.total) : 0 };
      } else if (queued?.includes(id)) {
        out[item.key] = { kind: "queued" };
      } else if (needsDownload(item) != null || item.missing) {
        out[item.key] = {
          kind: "needed",
          bytes: item.entry && needsDownload(item) === "install" ? gameDownloadBytes(item.entry.game) : null,
        };
      }
    }
    return out;
  }, [items, job, queued]);
}
