import AlbumOutlinedIcon from "@mui/icons-material/AlbumOutlined";
import { clsx } from "clsx";
import { useState } from "react";

import type { GameItem } from "./game_items";
import styles from "./games.module.css";
import pplusLogo from "./images/pplus.png";

/** GameTDB's box art language folder for a game ID's region letter (as Dolphin's cover download picks it). */
const GAMETDB_REGIONS: Record<string, string> = { E: "US", J: "JA", K: "KO", W: "ZH" };

/** A disc's box art at GameTDB, by game ID (GameCube discs are in the same folder). */
export const gameTdbCoverUrl = (gameId: string) =>
  `https://art.gametdb.com/wii/cover/${GAMETDB_REGIONS[gameId[3]] ?? "EN"}/${gameId}.png`;

type ArtSource = { url: string; cover: boolean };

/**
 * Where a game's picture may be, best first: the catalog's (its own as a catalog game, or the one for the mod's
 * launcher file), Project+'s logo, else its disc's box art: ours in the store if we serve one, then GameTDB's
 * (a disc holds no box art). The catalog decides, so a wrong picture is changed there
 * (tools/games/games.py art / icon / covers) and not in a launcher release. GameTDB's answers keep 30 days in the
 * HTTP cache.
 */
export function gameArtSources(item: GameItem, coversUrl: string | null): ArtSource[] {
  const art = item.art ?? item.entry?.game.art;
  if (art) {
    return [art];
  }
  if (item.pplus) {
    return [{ url: pplusLogo, cover: false }];
  }
  const gameId = item.build?.gameId ?? item.entry?.game.disc;
  if (!gameId || !/^[A-Z0-9]{6}$/.test(gameId)) {
    return [];
  }
  return [
    ...(coversUrl ? [{ url: `${coversUrl}${gameId}.png`, cover: true }] : []),
    { url: gameTdbCoverUrl(gameId), cover: true },
  ];
}

/**
 * The address of a game's picture as its chip shows it, made whole (Project+'s logo is the page's own file), for the
 * game switch's banner (docs/design/game-switch.md §4.8); null when it has none.
 */
export function gameArtUrl(item: GameItem, coversUrl: string | null): string | null {
  const source = gameArtSources(item, coversUrl)[0];
  if (!source) {
    return null;
  }
  try {
    return new URL(source.url, window.location.href).href;
  } catch {
    return null;
  }
}

/**
 * A game the player added themselves (Add game / Add mod folder): not built in and not a download of the catalog's.
 */
export const isPlayersOwn = (item: GameItem) => !!item.build && !item.build.builtIn && !item.build.catalogId;

/**
 * A game's picture: a mod's logo on a dark
 * tile, a disc's box art as it is, a disc mark where there is none (or none loaded).
 */
export const GameArt = ({
  item,
  coversUrl,
  size,
  className,
  markOwn,
  round,
}: {
  item: GameItem;
  coversUrl: string | null;
  size: number;
  className?: string;
  /**
   * A game the player added has its picture in a dashed frame, so their own copy of a mod reads apart from ours
   * with the same picture.
   */
  markOwn?: boolean;
  /**
   * In a circle, as the hover card's game (a logo inside it, a box art filling it, cropped): a mod's own fighter in
   * place of a stock icon P+ has not.
   */
  round?: boolean;
}) => {
  const sources = gameArtSources(item, coversUrl);
  const [failed, setFailed] = useState<readonly string[]>([]);
  const [loaded, setLoaded] = useState<string | null>(null);
  const shown = sources.find((source) => !failed.includes(source.url)) ?? null;
  // The disc mark stays until the picture is in: a site that is slow or down (GameTDB timed out for a while on
  // 2026-12-02) leaves the mark, not an empty frame, while the browser waits.
  const ready = !!shown && loaded === shown.url;
  return (
    <span
      className={clsx(
        styles.art,
        ready && shown.cover && styles.artCover,
        markOwn && isPlayersOwn(item) && styles.artOwn,
        round && styles.artRound,
        className,
      )}
      style={{ width: size, height: size }}
      data-testid="game-art"
      data-own={(markOwn && isPlayersOwn(item)) || undefined}
    >
      {shown && (
        <img
          key={shown.url}
          src={shown.url}
          alt=""
          draggable={false}
          style={ready ? undefined : { display: "none" }}
          onLoad={() => setLoaded(shown.url)}
          onError={() => setFailed((urls) => [...urls, shown.url])}
        />
      )}
      {!ready && <AlbumOutlinedIcon style={{ fontSize: Math.round(size * 0.55) }} />}
    </span>
  );
};
