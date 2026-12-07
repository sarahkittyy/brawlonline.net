import FileDownloadOutlinedIcon from "@mui/icons-material/FileDownloadOutlined";
import Button from "@mui/material/Button";
import React from "react";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import type { HomeGame } from "@/lib/home_games/use_home_games";
import { GameArt } from "@/pages/home/mods/game_art";
import { needsDownload } from "@/pages/home/mods/game_items";
import { PlayButtonsMessages } from "@/pages/home/play_buttons/play_buttons.messages";
import pb from "@/pages/home/play_buttons/play_buttons.module.css";

import styles from "./play_page.module.css";

/**
 * Home's panel when the one ticked game is a machine game (docs/design/every-game.md §3): its picture, Play (the
 * search of its lobbies, docs/design/play-anything.md) and who plays it now. Nothing of P+'s online flow, which
 * such a game has not.
 */
export const LobbyGamePanel = React.memo(function LobbyGamePanel({
  game,
  coversUrl,
  onPlay,
}: {
  game: HomeGame;
  coversUrl: string | null;
  onPlay: () => void;
}) {
  const download = needsDownload(game.item);
  return (
    <div className={styles.lobbyGame} data-testid="lobby-game-panel">
      <GameArt item={game.item} coversUrl={coversUrl} size={56} className={styles.lobbyArt} />
      <div className={pb.buttons}>
        <div className={pb.play}>
          <span className={pb.buttonSlot}>
            <Button
              variant="contained"
              color="primary"
              disableElevation={true}
              className={pb.button}
              onClick={onPlay}
              data-testid="lobby-game-play"
            >
              {PlayButtonMessages.play()}
            </Button>
          </span>
          <span className={pb.count}>
            {download && <FileDownloadOutlinedIcon className={pb.etaIcon} />}
            {PlayButtonsMessages.inQueue(game.item.inQueue)}
            {` · ${PlayButtonsMessages.inGame(game.item.inGame)}`}
          </span>
        </div>
      </div>
    </div>
  );
});
