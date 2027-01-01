import type { EventSettings } from "@accounts/tournament_types";
import { PRODUCT_NAME } from "@common/product";
import Button from "@mui/material/Button";
import { useNavigate } from "react-router-dom";

import { HeaderMessages } from "@/app/header/header.messages";
import { useEmissaryDialog } from "@/lib/emissary/use_emissary_dialog";
import { installGame } from "@/lib/games/use_games";
import { useSettingsModal } from "@/lib/hooks/use_settings_modal";
import type { GameNeed } from "@/lib/tournaments/game_ready";
import { useGameNeed } from "@/lib/tournaments/game_ready";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";

import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";
import own from "./you_strip.module.css";

/** The event's game or disc is missing here: which, and the button that gets it. Nothing when it can be played. */
export const GameNeeded = ({ settings }: { settings: Pick<EventSettings, "game" | "pluginGame"> }) => {
  const need = useGameNeed(settings);
  const navigate = useNavigate();
  const { open: openSettings } = useSettingsModal();
  if (!need) {
    return null;
  }
  const shown = lineOf(need);
  const go = () => {
    switch (need.kind) {
      case "disc":
        return openSettings("/settings/game-options");
      case "download":
        return void installGame(need.catalogId);
      case "emissary":
        // (Set up is all that is asked for here: its popup's Play starts the game as Play does.)
        return useEmissaryDialog.getState().openDialog();
      case "other":
        return navigate(OTHER_GAMES_PATH);
    }
  };
  return (
    <div className={own.needed} data-testid="game-needed" data-kind={need.kind}>
      <span className={own.neededText}>{shown.text}</span>
      {shown.act && (
        <Button
          size="small"
          color="inherit"
          variant="outlined"
          className={styles.plainButton}
          data-testid="game-needed-act"
          onClick={go}
        >
          {shown.act}
        </Button>
      )}
    </div>
  );
};

/** What it says and its button's word; no button while the download is on its way. */
export function lineOf(need: GameNeed): { text: string; act?: string } {
  switch (need.kind) {
    case "disc":
      return {
        text: need.chosen ? HeaderMessages.isoWillNotWork(PRODUCT_NAME) : HeaderMessages.noMeleeIsoFile(),
        act: HeaderMessages.settings(),
      };
    case "download":
      return need.download.kind === "needed"
        ? { text: ModsMessages.downloadGameTitle(need.name), act: ModsMessages.download() }
        : {
            text:
              need.download.kind === "running"
                ? `${need.name}: ${Math.floor(need.download.fill * 100)}%`
                : `${need.name}: ${Messages.waiting()}`,
          };
    case "emissary":
      return { text: ModsMessages.downloadGameTitle("EmissaryRecomp"), act: ModsMessages.download() };
    case "other":
      return { text: ModsMessages.needBuild(need.name, need.hash), act: Messages.manageOtherGames() };
  }
}
