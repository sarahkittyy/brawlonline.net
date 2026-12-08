import type { RulesetView } from "@accounts/types";
import type { OnlineGame } from "@common/online_games";
import { PPLUS_ONLINE_GAME } from "@common/online_games";
import RuleOutlinedIcon from "@mui/icons-material/RuleOutlined";
import ButtonBase from "@mui/material/ButtonBase";
import Tooltip from "@mui/material/Tooltip";
import { useNavigate } from "react-router-dom";

import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { rulesetForGame, useRememberedRuleset } from "@/lib/rulesets/use_remembered_ruleset";
import { PublicRoomsMessages } from "@/pages/home/overview/public_rooms/public_rooms.messages";
import { RulesetBoxMessages } from "@/pages/home/overview/public_rooms/ruleset_box.messages";

import styles from "./play_page.module.css";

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
 * Rulesets, where Use picks another. `game` is the game Create room makes the room in (default: the client's): the
 * remembered ruleset shows only when it is that game's, else the game's own default, which is what the room starts
 * with (one remembered ruleset for every game; mm plays no other game's in a room).
 */
export const RulesetChip = ({ game: roomGame }: { game?: OnlineGame } = {}) => {
  const { ruleset: remembered } = useRememberedRuleset();
  const { game: clientGame } = useOnlineGame();
  const game = roomGame ?? clientGame;
  const navigate = useNavigate();
  const r = rulesetForGame(remembered, game.id)?.ruleset;
  const name = roomRulesName(remembered, game);
  const tooltip = r ? PublicRoomsMessages.rulesetTooltip(r.name, r.version, r.by ?? "") : name;
  return (
    <Tooltip title={tooltip} placement="top" enterDelay={400} disableInteractive={true}>
      <ButtonBase className={styles.ruleset} onClick={() => navigate("/main/rulesets")} data-testid="room-ruleset">
        <RuleOutlinedIcon className={styles.rulesetIcon} />
        <span className={styles.rulesetName}>{name}</span>
      </ButtonBase>
    </Tooltip>
  );
};
