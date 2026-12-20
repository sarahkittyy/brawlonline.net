/**
 * "Download Cobalt 1.35.2?" No / Yes, asked before watching a live game of a mod the player hasn't starts its download
 * (bug report #886: a mis-click on Spectate's list downloaded a whole game). Mounted once in app.tsx; Spectate's rows
 * and the Friends list's Watch ask through `askWatchDownload` (watch_game.ts). As Other Games' "Delete REX?".
 */
import { gameDownloadBytes } from "@dolphin/games/types";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import { create } from "zustand";

import { useGames } from "@/lib/games/use_games";
import { ModsMessages as Messages } from "@/pages/home/mods/mods.messages";

type Ask = { name: string; bytes: number };

type Store = { ask: Ask | null; resolve: ((yes: boolean) => void) | null };

export const useWatchDownloadDialog = create<Store>(() => ({ ask: null, resolve: null }));

const answer = (yes: boolean) => {
  const { resolve } = useWatchDownloadDialog.getState();
  useWatchDownloadDialog.setState({ ask: null, resolve: null });
  resolve?.(yes);
};

/** Asks whether to download catalog game `catalogId` (`name`: the build's own name); resolves to the answer. */
export function askWatchDownload(catalogId: string, name: string): Promise<boolean> {
  const entry = useGames.getState().state?.games.find((e) => e.game.id === catalogId);
  return new Promise<boolean>((resolve) => {
    // (a second ask while one is open: the first is a No)
    useWatchDownloadDialog.getState().resolve?.(false);
    useWatchDownloadDialog.setState({ ask: { name, bytes: entry ? gameDownloadBytes(entry.game) : 0 }, resolve });
  });
}

export const WatchDownloadDialog = () => {
  const ask = useWatchDownloadDialog((s) => s.ask);
  return (
    <Dialog open={ask !== null} onClose={() => answer(false)} maxWidth="xs">
      <DialogTitle>{ask && Messages.downloadGameTitle(ask.name)}</DialogTitle>
      {ask && ask.bytes > 0 && <DialogContent>{Messages.megabytes(ask.bytes)}</DialogContent>}
      <DialogActions>
        <Button onClick={() => answer(false)}>{Messages.no()}</Button>
        <Button variant="contained" onClick={() => answer(true)} data-testid="watch-download-yes">
          {Messages.yes()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};
