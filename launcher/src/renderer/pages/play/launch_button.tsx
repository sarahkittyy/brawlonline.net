import { PPLUS_ONLINE_GAME } from "@common/online_games";
import { GAME_NAME } from "@common/product";
import PlayArrowRoundedIcon from "@mui/icons-material/PlayArrowRounded";
import Button from "@mui/material/Button";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

import { ShellMessages } from "@/app/shell/shell.messages";
import { SplitButton } from "@/components/split_button/split_button";
import { usePlay } from "@/lib/dolphin/use_play";
import { installGame } from "@/lib/games/use_games";
import { chipPlayers, onlineGameOf } from "@/lib/home_games/home_game";
import { useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGames } from "@/lib/home_games/use_home_games";
import { useHomeGames } from "@/lib/home_games/use_home_games";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useLaunchGameOnPlay } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useRoomList } from "@/lib/social/use_room_list";
import { GameArt } from "@/pages/home/mods/game_art";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { GameSettingsMessages } from "@/pages/settings/game_settings/game_settings.messages";
import { useServices } from "@/services";

import { useChipDownloads } from "./game_chips/game_chips";
import { GamePickMenu } from "./game_pick_menu";
import styles from "./launch_button.module.css";
import { PlayPageMessages } from "./play_page.messages";

/**
 * Starts a game (or Dolphin), as the old header's Play button did, whichever games are ticked: Project+ until another
 * game is picked in its menu (the arrow part, board card 2026-12-08), then that one until another is. Picking only
 * picks (a game not on this computer starts downloading, and Launch waits for it); the button's own part starts the
 * game. Before, it was always Project+ (board card, 2026-12-08: it named whatever game the client was switched to, so
 * after a mod chip's Play offline it said "Launch Cobalt 1.34" with Project+ ticked), so the name changes only when
 * the player picks, never with the ticks. The client is switched to the game first, so the open Dolphin takes its
 * rooms and searches (handOffRefusedBy) and the switch stays until the ticks change, as a Play row's does.
 */
export const LaunchButton = ({ home }: { home: HomeGames }) => {
  const play = usePlay();
  const navigate = useNavigate();
  const [launchGame] = useLaunchGameOnPlay();
  const { game, setGame } = useOnlineGame();
  const picked = useGameChips((s) => s.launchGame);
  const setPicked = useGameChips((s) => s.setLaunchGame);
  const downloads = useChipDownloads(home.library.items);
  const rooms = useRoomList();
  const list = rooms.uid && !rooms.query.isError ? rooms.query.data : undefined;
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const { showError } = useToasts();
  const { dolphinService } = useServices();
  const chip = home.chips.find((c) => c.item.key === picked) ?? home.chips.find((c) => c.item.pplus) ?? null;
  const online = chip ? onlineGameOf(chip.item) : null;
  const launch = async () => {
    if (chip && !online) {
      // A machine game plays offline on the Games page, as its chip's Play offline does.
      const state: OtherGamesLocationState = { game: chip.item.key, play: "offline" };
      navigate(OTHER_GAMES_PATH, { state });
      return;
    }
    const id = online?.id ?? PPLUS_ONLINE_GAME;
    if (game.id !== id) {
      await setGame(id);
    }
    // One game launched: its searches play it alone (docs/design/game-switch.md §4.6).
    await dolphinService.prepareSearchGames([]).catch(() => undefined);
    await play({});
  };
  if (!launchGame || !chip) {
    return (
      <Button
        variant="contained"
        className={styles.launch}
        startIcon={<PlayArrowRoundedIcon />}
        onClick={() => void launch()}
        data-testid="launch-game"
      >
        {launchGame ? GameSettingsMessages.launchMelee(GAME_NAME) : GameSettingsMessages.launchDolphin()}
      </Button>
    );
  }
  const pick = (key: string) => {
    setPicked(key);
    const item = home.chips.find((c) => c.item.key === key)?.item;
    const id = item?.entry?.game.id;
    if (item && id && downloads[key]?.kind === "needed") {
      void installGame(id).catch((err: unknown) => showError(err instanceof Error ? err.message : String(err)));
    }
  };
  return (
    <>
      <SplitButton
        variant="contained"
        className={styles.launch}
        startIcon={<GameArt item={chip.item} coversUrl={home.library.coversUrl} size={22} />}
        label={GameSettingsMessages.launchMelee(chip.label)}
        onClick={() =>
          void launch().catch((err: unknown) => showError(err instanceof Error ? err.message : String(err)))
        }
        disabled={downloads[chip.item.key] != null}
        menuLabel={ShellMessages.otherGames()}
        onMenu={setAnchor}
        menuOpen={anchor !== null}
        testId="launch-game"
        menuTestId="launch-game-pick"
      />
      <GamePickMenu
        anchor={anchor}
        items={home.chips.map((c) => ({
          key: c.item.key,
          label: c.label,
          art: <GameArt item={c.item} coversUrl={home.library.coversUrl} size={28} />,
          players: chipPlayers(c.item, list),
          download: downloads[c.item.key] != null,
        }))}
        picked={chip.item.key}
        onPick={pick}
        onClose={() => setAnchor(null)}
        footnote={PlayPageMessages.launchGameTraining()}
        testId="launch-game-menu"
      />
    </>
  );
};

/** Home's launch button on another page. */
export const HomeLaunchButton = () => <LaunchButton home={useHomeGames()} />;
