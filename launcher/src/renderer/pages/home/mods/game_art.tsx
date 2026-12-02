import AlbumOutlinedIcon from "@mui/icons-material/AlbumOutlined";
import { clsx } from "clsx";
import { useState } from "react";

import type { GameItem } from "./game_items";
import styles from "./games.module.css";
import pplusLogo from "./images/pplus.png";

/** Where a game's picture is: the catalog's own, Project+'s logo, else its disc's box art in the store. */
export function gameArtSource(item: GameItem, coversUrl: string | null): { url: string; cover: boolean } | null {
  if (item.entry?.game.art) {
    return item.entry.game.art;
  }
  if (item.pplus) {
    return { url: pplusLogo, cover: false };
  }
  const gameId = item.build?.gameId ?? item.entry?.game.disc;
  if (coversUrl && gameId && /^[A-Z0-9]{6}$/.test(gameId)) {
    return { url: `${coversUrl}${gameId}.png`, cover: true };
  }
  return null;
}

/**
 * A game's picture (Sarah's board, 2026-12-02: "i like the game disk thumbnails for sure"): a mod's logo on a dark
 * tile, a disc's box art as it is, a disc mark where there is none (or it did not load).
 */
export const GameArt = ({
  item,
  coversUrl,
  size,
  className,
}: {
  item: GameItem;
  coversUrl: string | null;
  size: number;
  className?: string;
}) => {
  const source = gameArtSource(item, coversUrl);
  const [failed, setFailed] = useState<string | null>(null);
  const shown = source && failed !== source.url ? source : null;
  return (
    <span
      className={clsx(styles.art, shown?.cover && styles.artCover, className)}
      style={{ width: size, height: size }}
      data-testid="game-art"
    >
      {shown ? (
        <img src={shown.url} alt="" draggable={false} onError={() => setFailed(shown.url)} />
      ) : (
        <AlbumOutlinedIcon style={{ fontSize: Math.round(size * 0.55) }} />
      )}
    </span>
  );
};
