import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogTitle from "@mui/material/DialogTitle";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import { useState } from "react";

import type { GameItem } from "@/pages/home/mods/game_items";
import { ModsMessages as Messages } from "@/pages/home/mods/mods.messages";

/** A chip's right click: its game and where the pointer was. */
export type ChipMenuAt = { item: GameItem; x: number; y: number };

export type GameChipMenuProps = {
  /** The chip right-clicked, while its menu shows. */
  at: ChipMenuAt | null;
  onClose: () => void;
  /** "Play offline": the game alone, no room (a game not on this computer downloads first). */
  onPlayOffline: (item: GameItem) => void;
  /** Play offline is not available for the game now (its download is running or waits its turn). */
  offlineDisabled?: (item: GameItem) => boolean;
  /** "Delete locally" (after "Delete X?" Yes): a downloaded game of the catalog. */
  onDelete: (item: GameItem) => void;
  /** "Remove": a game the player added, off the list (its files stay). */
  onRemove: (item: GameItem) => void;
};

/**
 * A Home game chip's right click (board card, 2026-12-08): Play offline, and Delete locally for a downloaded game
 * (Remove for one the player added), as the Games page's sidebar has them (games_rail.tsx), with its "Delete X?".
 */
export const GameChipMenu = ({
  at,
  onClose,
  onPlayOffline,
  offlineDisabled,
  onDelete,
  onRemove,
}: GameChipMenuProps) => {
  const [deleting, setDeleting] = useState<GameItem | null>(null);
  const build = at?.item.build;
  const run = (fn: (item: GameItem) => void) => () => {
    const item = at?.item;
    onClose();
    if (item) {
      fn(item);
    }
  };
  return (
    <>
      <Menu
        open={at !== null}
        onClose={onClose}
        anchorReference="anchorPosition"
        anchorPosition={at ? { top: at.y, left: at.x } : undefined}
        data-testid="game-chip-menu"
      >
        {at && (
          <MenuItem
            disabled={offlineDisabled?.(at.item)}
            onClick={run(onPlayOffline)}
            data-testid="game-chip-play-offline"
          >
            {Messages.playOffline()}
          </MenuItem>
        )}
        {build?.catalogId && (
          <MenuItem onClick={run(setDeleting)} data-testid="game-chip-delete">
            {Messages.deleteLocally()}
          </MenuItem>
        )}
        {build && !build.builtIn && (
          <MenuItem onClick={run(onRemove)} data-testid="game-chip-remove">
            {Messages.remove()}
          </MenuItem>
        )}
      </Menu>
      <Dialog open={deleting !== null} onClose={() => setDeleting(null)} maxWidth="xs">
        <DialogTitle>{deleting && Messages.deleteGameTitle(deleting.name)}</DialogTitle>
        <DialogActions>
          <Button onClick={() => setDeleting(null)}>{Messages.no()}</Button>
          <Button
            variant="contained"
            onClick={() => {
              const item = deleting;
              setDeleting(null);
              if (item) {
                onDelete(item);
              }
            }}
            data-testid="game-chip-delete-yes"
          >
            {Messages.yes()}
          </Button>
        </DialogActions>
      </Dialog>
    </>
  );
};
