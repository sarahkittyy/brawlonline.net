import type { EventGame as OtherGame, EventSettings } from "@accounts/tournament_types";
import type { ModsState } from "@dolphin/mods/types";
import AlbumOutlinedIcon from "@mui/icons-material/AlbumOutlined";

import { useHomeGames } from "@/lib/home_games/use_home_games";
import { eventGameName, mainGameItem, mainGameOf } from "@/lib/tournaments/event_games";
import { codeNames, eventStanding } from "@/lib/tournaments/other_games";
import { CodesChip } from "@/pages/home/mods/codes_dialog";
import { GameArt } from "@/pages/home/mods/game_art";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { PartChip } from "@/pages/home/mods/mods_view";

import styles from "./tournaments.module.css";

/** What an event plays, by its name, with a main game's picture as Home has it. */
export const EventGame = ({ settings }: { settings: Pick<EventSettings, "game" | "pluginGame"> }) => (
  <GameName otherGame={settings.game?.build.name} pluginGame={settings.pluginGame} />
);

/** The same by what the list of tournaments says of an event: an Other Games game's name (with a disc
 * for a picture), or a main game's id. */
export const GameName = ({ otherGame, pluginGame }: { otherGame?: string | null; pluginGame?: string }) => {
  const home = useHomeGames();
  const item = otherGame ? undefined : mainGameItem(home, mainGameOf(pluginGame).id);
  const name = otherGame || eventGameName({ pluginGame }, home);
  return (
    <span className={styles.gameName} title={name} data-testid="event-game-name">
      {item && <GameArt item={item} coversUrl={home.library.coversUrl} size={18} />}
      {otherGame && <AlbumOutlinedIcon style={{ fontSize: 18 }} />}
      <span className={styles.gameNameText}>{name}</span>
    </span>
  );
};

/**
 * What an Other Games event plays (docs/design/tournaments.md §19.2), as the Other Games page shows a room's
 * game: its disc and its SD card as chips, and its codes. With the viewer's own games (`mods`) the chips say
 * where they stand: whether they have a game on the event's disc (without it they cannot play, and nothing can
 * send a disc), and whether their card is the event's (a different card is fine: the host's card is the room's).
 */
export const EventGameChips = ({
  game,
  mods,
  checked = true,
  named = true,
}: {
  game: OtherGame;
  /** The viewer's Other Games state; null: the chips show the event's game as it is. */
  mods: ModsState | null;
  /** The viewer's games of it were checked (`useEventStanding`); until then the chips say nothing of theirs. */
  checked?: boolean;
  /** The game's name before the chips. */
  named?: boolean;
}) => {
  const standing = eventStanding(game, mods, checked);
  const { build } = game;
  const gameId = build.discLabel?.split(" ")[0];
  const disc = standing ? standing.disc : null;
  const sd = standing ? standing.sd : null;
  return (
    <span className={styles.eventGame} data-testid="event-game">
      {named && <span className={styles.eventGameName}>{build.name}</span>}
      {build.disc && (
        <PartChip
          label={ModsMessages.discPart(gameId)}
          hash={build.disc}
          match={disc}
          tooltip={
            disc == null
              ? build.discLabel ?? ""
              : disc === "same"
              ? ModsMessages.discMatches()
              : gameId?.startsWith("RSB")
              ? ModsMessages.discDiffers(build.discLabel)
              : ModsMessages.discDiffersGame(build.discLabel)
          }
        />
      )}
      {(build.sd || sd === "wrong") && (
        <PartChip
          label={ModsMessages.sdPart()}
          hash={build.sd || "-"}
          match={sd}
          tooltip={
            sd == null
              ? ModsMessages.sdPart()
              : sd === "same"
              ? ModsMessages.sdMatches()
              : sd === "differs"
              ? ModsMessages.sdDiffers()
              : build.sd
              ? ModsMessages.sdMissing()
              : ModsMessages.sdExtra()
          }
        />
      )}
      {game.codes.length > 0 && <CodesChip names={codeNames(game.codes)} />}
    </span>
  );
};
