import type { RulesetView } from "@accounts/types";
import type { OnlineGame } from "@common/online_games";
import { PPLUS_ONLINE_GAME } from "@common/online_games";
import ArrowDropDownRoundedIcon from "@mui/icons-material/ArrowDropDownRounded";
import RuleOutlinedIcon from "@mui/icons-material/RuleOutlined";
import ButtonBase from "@mui/material/ButtonBase";
import Tooltip from "@mui/material/Tooltip";
import { useState } from "react";
import { useNavigate } from "react-router-dom";

import { useAccount } from "@/lib/hooks/use_account";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { rulesetForGame, rulesetTitle, useRememberedRuleset } from "@/lib/rulesets/use_remembered_ruleset";
import { RulesetBoxMessages } from "@/pages/home/overview/public_rooms/ruleset_box.messages";

import styles from "./play_page.module.css";
import { RulesetMenu } from "./ruleset_menu";

/**
 * The name of the rules a room of `game` starts with: the remembered ruleset when it is that game's, else the game's
 * own rules (P+'s, or the mod's from mm's games table).
 */
export function roomRulesName(remembered: RulesetView | null | undefined, game: OnlineGame): string {
  const r = rulesetForGame(remembered ?? null, game.id)?.ruleset;
  return r
    ? `${r.name} v${r.version}`
    : RulesetBoxMessages.defaultRules(game.id === PPLUS_ONLINE_GAME ? "P+" : game.name);
}

/**
 * The ruleset new rooms start with, left of Create room (docs/design/launcher-redesign.md §7, §8): its icon and name,
 * no box, so the Public rooms row stays on one line (the name gives way first, then all but the icon). A click opens
 * its menu (ruleset_menu.tsx), which picks another or goes back to the default; logged out, the Rulesets page, which
 * asks to log in. `game` is the game Create room makes the room in (default: the client's): the
 * remembered ruleset shows only when it is that game's, else the game's own default, which is what the room starts
 * with (one remembered ruleset for every game; mm plays no other game's in a room).
 */
export const RulesetChip = ({ game: roomGame }: { game?: OnlineGame } = {}) => {
  const { ruleset: remembered } = useRememberedRuleset();
  const { game: clientGame } = useOnlineGame();
  const game = roomGame ?? clientGame;
  const navigate = useNavigate();
  const uid = useAccount((s) => s.user?.uid);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const view = rulesetForGame(remembered, game.id);
  const name = roomRulesName(remembered, game);
  return (
    <>
      <Tooltip
        title={anchor ? "" : view ? rulesetTitle(view) : name}
        placement="top"
        enterDelay={400}
        disableInteractive={true}
      >
        <ButtonBase
          className={styles.ruleset}
          aria-haspopup="dialog"
          aria-expanded={anchor !== null}
          onClick={(e) => (uid ? setAnchor(e.currentTarget) : navigate("/main/rulesets"))}
          data-testid="room-ruleset"
        >
          <RuleOutlinedIcon className={styles.rulesetIcon} />
          <span className={styles.rulesetName}>{name}</span>
          <ArrowDropDownRoundedIcon className={styles.rulesetIcon} />
        </ButtonBase>
      </Tooltip>
      <RulesetMenu anchor={anchor} game={game} onClose={() => setAnchor(null)} />
    </>
  );
};
