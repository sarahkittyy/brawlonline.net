import FileDownloadOutlinedIcon from "@mui/icons-material/FileDownloadOutlined";
import Button from "@mui/material/Button";
import React from "react";

import type { HomeGame } from "@/lib/home_games/use_home_games";
import { GameArt } from "@/pages/home/mods/game_art";
import { needsDownload, playersOf } from "@/pages/home/mods/game_items";
import { PublicRoomsMessages } from "@/pages/home/overview/public_rooms/public_rooms.messages";
import { PlayButtonsMessages } from "@/pages/home/play_buttons/play_buttons.messages";
import pb from "@/pages/home/play_buttons/play_buttons.module.css";

import styles from "./play_page.module.css";

/**
 * Home's panel for a ticked machine game when only machine games are ticked (docs/design/every-game.md §3): its
 * picture, Create room and how many play it in rooms. Rooms only, no search (Sarah's board, 2026-12-07: "i'd drop the
 * play. just rooms only for other games"), and nothing of P+'s online flow, which such a game has not.
 */
export const LobbyGamePanel = React.memo(function LobbyGamePanel({
  game,
  coversUrl,
  named = false,
  onCreate,
}: {
  game: HomeGame;
  coversUrl: string | null;
  /** Its name beside its picture (several machine games ticked, a panel each). */
  named?: boolean;
  onCreate: () => void;
}) {
  const download = needsDownload(game.item);
  return (
    <div className={styles.lobbyGame} data-testid="lobby-game-panel">
      <GameArt item={game.item} coversUrl={coversUrl} size={named ? 40 : 56} className={styles.lobbyArt} />
      {named && <span className={styles.lobbyName}>{game.label}</span>}
      <div className={pb.buttons}>
        <div className={pb.play}>
          <span className={pb.buttonSlot}>
            <Button
              variant="contained"
              color="primary"
              disableElevation={true}
              className={pb.button}
              onClick={onCreate}
              data-testid="lobby-game-create"
            >
              {PublicRoomsMessages.createRoom()}
            </Button>
          </span>
          <span className={pb.count}>
            {download && <FileDownloadOutlinedIcon className={pb.etaIcon} />}
            {PlayButtonsMessages.inGame(playersOf(game.item))}
          </span>
        </div>
      </div>
    </div>
  );
});
