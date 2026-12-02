import Button from "@mui/material/Button";
import Tooltip from "@mui/material/Tooltip";

import { ShellMessages } from "@/app/shell/shell.messages";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { playersOf } from "@/pages/home/mods/game_items";
import games from "@/pages/home/mods/games.module.css";
import { PlayButtonsMessages } from "@/pages/home/play_buttons/play_buttons.messages";

import styles from "./other_games_block.module.css";

/** How many games the block features: one row (Sarah's board, 2026-12-02: "make "other games" one row, not two"). */
export const FEATURED_GAMES = 4;

export type OtherGamesBlockViewProps = {
  /** The games to feature, in order (never Project+: the three Play buttons are its). */
  items: GameItem[];
  coversUrl: string | null;
  /** The button: Other Games, as it was left. */
  onOpen: () => void;
  /** A tile: Other Games with that game picked. */
  onPick: (item: GameItem) => void;
};

/**
 * Beside the three Play buttons (docs/design/play-anything.md; Sarah's board, 2026-12-02: "i like the fourth button
 * on the side a bit more", "we could feature other mods that aren't P+ as tiles, so it's more obvious", "it should
 * have a tooltip that just says "Any Wii / Gamecube Game""): the way to every other game, over one row of the
 * games' pictures, each with how many play it now.
 */
export const OtherGamesBlockView = ({ items, coversUrl, onOpen, onPick }: OtherGamesBlockViewProps) => (
  <div className={styles.block} data-testid="other-games-block">
    <Tooltip title={PlayButtonsMessages.otherGamesTooltip()} placement="top" enterDelay={400} disableInteractive={true}>
      <span className={styles.buttonSlot}>
        <Button
          variant="contained"
          color="primary"
          disableElevation={true}
          className={styles.button}
          onClick={onOpen}
          data-testid="play-other-games"
        >
          {ShellMessages.otherGames()}
        </Button>
      </span>
    </Tooltip>
    {items.length > 0 && (
      <div className={styles.tiles}>
        {items.slice(0, FEATURED_GAMES).map((item) => (
          <Tooltip key={item.key} title={item.name} placement="bottom" disableInteractive={true}>
            <button
              type="button"
              className={games.tile}
              aria-label={item.name}
              data-game={item.key}
              onClick={() => onPick(item)}
            >
              <GameArt item={item} coversUrl={coversUrl} size={38} />
              {playersOf(item) > 0 && <span className={games.corner}>{playersOf(item)}</span>}
            </button>
          </Tooltip>
        ))}
      </div>
    )}
  </div>
);
