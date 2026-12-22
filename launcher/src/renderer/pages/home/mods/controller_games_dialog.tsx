import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import ExpandMoreRoundedIcon from "@mui/icons-material/ExpandMoreRounded";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import { clsx } from "clsx";
import React, { useEffect, useState } from "react";

import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";

import styles from "./controller_games_dialog.module.css";
import { GameArt } from "./game_art";
import type { GameItem } from "./game_items";
import games from "./games.module.css";

type PickerTab = "installed" | "catalog";

/**
 * Controller-friendly Game & Mod switcher for the Games page. Replaces the permanent right sidebar with
 * an uncluttered installed-games grid by default and tucks downloadable catalog mods under a secondary tab.
 */
export const ControllerGamesPicker = React.memo(function ControllerGamesPicker({
  picked,
  items,
  coversUrl,
  onPick,
}: {
  picked: GameItem | null;
  items: GameItem[];
  coversUrl: string | null;
  onPick: (item: GameItem) => void;
}) {
  const controllerMode = useSettingsControllerMode();
  const [open, setOpen] = useState(false);

  const installed = items.filter((item) => item.build != null);
  const catalog = items.filter((item) => item.build == null);
  const [tab, setTab] = useState<PickerTab>(installed.length > 0 ? "installed" : "catalog");

  useEffect(() => {
    if (open) {
      setTab(installed.length > 0 ? "installed" : "catalog");
    }
  }, [open, installed.length]);

  if (!controllerMode || items.length === 0) {
    return null;
  }

  const list = tab === "installed" ? installed : catalog;

  return (
    <>
      <button
        type="button"
        className={games.controllerPickerButton}
        onClick={() => setOpen(true)}
        data-testid="mods-pick-game"
      >
        {picked && <GameArt item={picked} coversUrl={coversUrl} size={26} />}
        <span>{picked?.name ?? "Select Game"}</span>
        <span className={games.controllerPickerCount}>{installed.length} installed</span>
        <ExpandMoreRoundedIcon fontSize="small" />
      </button>
      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        maxWidth="md"
        fullWidth={true}
        PaperProps={{ className: styles.paper }}
        data-testid="mods-game-submenu"
      >
        <div className={styles.header}>
          <div className={styles.titleGroup}>
            <h2 className={styles.title}>Games & Mods</h2>
            <div className={styles.tabs} role="tablist">
              <button
                type="button"
                role="tab"
                aria-selected={tab === "installed"}
                className={clsx(styles.tab, tab === "installed" && styles.tabOn)}
                onClick={() => setTab("installed")}
              >
                <span>Installed</span>
                <span className={styles.tabCount}>{installed.length}</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={tab === "catalog"}
                className={clsx(styles.tab, tab === "catalog" && styles.tabOn)}
                onClick={() => setTab("catalog")}
              >
                <span>Catalog Mods</span>
                <span className={styles.tabCount}>{catalog.length}</span>
              </button>
            </div>
          </div>
          <IconButton size="small" aria-label="Close game picker" onClick={() => setOpen(false)}>
            <CloseRoundedIcon fontSize="small" />
          </IconButton>
        </div>
        <div className={styles.body}>
          {list.length === 0 ? (
            <div className={styles.empty}>
              {tab === "installed"
                ? "No games installed yet. Switch to Catalog Mods to download one."
                : "All catalog mods are already installed."}
            </div>
          ) : (
            <div className={styles.grid}>
              {list.map((item) => {
                const selected = picked?.key === item.key;
                const active = item.inQueue + item.inGame;
                return (
                  <button
                    key={item.key}
                    type="button"
                    className={clsx(styles.card, selected && styles.cardSelected)}
                    onClick={() => {
                      onPick(item);
                      setOpen(false);
                    }}
                    data-testid={`mods-pick-${item.key}`}
                  >
                    <GameArt item={item} coversUrl={coversUrl} size={42} />
                    <div className={styles.cardMeta}>
                      <span className={styles.cardName}>{item.name}</span>
                      <span className={styles.cardSub}>
                        {item.starred && <StarRoundedIcon className={styles.star} />}
                        {active > 0
                          ? `${active} active`
                          : item.build
                          ? item.entry?.status === "update"
                            ? "Update ready"
                            : "Installed"
                          : "Available to download"}
                      </span>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </Dialog>
    </>
  );
});
