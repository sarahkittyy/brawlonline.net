import type { GameItem } from "@/pages/home/mods/game_items";
import { ReplayGamesContext } from "@/pages/replays/replay_games";

import { PlayerBadge } from "./player_badge";

type PlayerBadgeProps = React.ComponentProps<typeof PlayerBadge>;

export default {
  title: "containers/ReplayBrowser/ReplayFile/TeamElements/PlayerBadge",
  // More on argTypes: https://storybook.js.org/docs/react/api/argtypes
  argTypes: {},
};

export const NullValues = () => {
  return generateBadge({ characterId: undefined, characterColor: undefined });
};

export const TagVariants = () => {
  return (
    <div>
      <div style={{ padding: "10px 0" }}>{generateBadge({ isWinner: true, text: "A" })}</div>
      <div style={{ padding: "10px 0" }}>{generateBadge({ isWinner: true, text: "A longer tag" })}</div>
      <div style={{ padding: "10px 0" }}>{generateBadge({ isWinner: true, text: "A really really long tag" })}</div>
    </div>
  );
};

export const ConnectCodeVariant = () => {
  return generateBadge({ variant: "code", text: "ABC#123" });
};

export const WinnerVariants = () => {
  return generateBadgeRow({ variant: "code", text: "ABC#123", isWinner: true });
};

export const AllCharacterBadges = () => {
  const badges: React.ReactNode[] = [];
  for (let i = 0; i <= 25; i++) {
    badges.push(<div key={i}>{generateBadgeRow({ characterId: i })}</div>);
  }
  return <div>{badges}</div>;
};

/** REX's library entry, with the catalog's picture (brawlonline.net's store). */
const REX_LIBRARY = {
  items: [
    {
      key: "rex",
      pplus: false,
      build: { catalogId: "rex" },
      art: { url: "https://brawlonline.net/downloads/games/art/rex-28cee4fb.png", cover: false },
    } as unknown as GameItem,
  ],
  coversUrl: null,
};

/**
 * A REX game: Cloud (0x4F, REX's own) gets the game's picture in a circle; Marth gets P+'s icon (the game's picture too
 * where P+'s icons are not loaded, as in Storybook).
 */
export const ModFighters = () => (
  <ReplayGamesContext.Provider value={REX_LIBRARY}>
    <div style={{ padding: "10px 0" }}>
      {generateBadge({ gameBuild: "rex_:747b3fc31200c2aea36293fa91b2c657", characterId: 0x4f, text: "SARA#694" })}
      {generateBadge({
        gameBuild: "rex_:747b3fc31200c2aea36293fa91b2c657",
        characterId: 0x13,
        port: 2,
        text: "IMPY#5",
      })}
    </div>
    <div style={{ padding: "10px 0" }}>
      {generateBadge({
        gameBuild: "rex_:747b3fc31200c2aea36293fa91b2c657",
        characterId: 0x4f,
        isWinner: true,
        text: "SARA#694",
      })}
      {generateBadge({
        gameBuild: "rex_:747b3fc31200c2aea36293fa91b2c657",
        characterId: 0x4f,
        port: 2,
        text: "IMPY#5",
      })}
    </div>
  </ReplayGamesContext.Provider>
);

const defaultProps: PlayerBadgeProps = {
  variant: "tag",
  characterId: 20,
  characterColor: 0,
  port: 1,
  text: "Player 1",
};

function generateBadge(options: Partial<PlayerBadgeProps>) {
  return <PlayerBadge {...defaultProps} {...options} />;
}

function generateBadgeRow(options: Partial<PlayerBadgeProps>) {
  const badges = [1, 2, 3, 4].map((port) => {
    return (
      <div style={{ display: "inline-block", padding: "0 5px" }} key={port}>
        {generateBadge({ port, text: `Player ${port}`, ...options })}
      </div>
    );
  });
  return <div style={{ padding: "5px 0" }}>{badges}</div>;
}
