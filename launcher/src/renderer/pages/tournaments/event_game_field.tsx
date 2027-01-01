import type { EventSettings } from "@accounts/tournament_types";
import type { ModBuild } from "@dolphin/mods/types";
import ListSubheader from "@mui/material/ListSubheader";
import MenuItem from "@mui/material/MenuItem";
import TextField from "@mui/material/TextField";
import { useMemo } from "react";

import { mainGameOf, otherGamesFor, useMainGames } from "@/lib/tournaments/event_games";
import { useModsState } from "@/lib/tournaments/other_games";
import { GameArt } from "@/pages/home/mods/game_art";
import { useServices } from "@/services";

import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

const MAIN = "main:";
const OTHER = "other:";
/** The Other Games game the event has, when it is none of this computer's. */
const EVENTS_OWN = "event";

/**
 * What an event plays (docs/design/tournaments.md §22): Home's games first, as Home has them (the same games, names,
 * order and pictures, from the server's table and the catalog), played in their own rooms; then the TO's Other Games,
 * without the ones that are on Home already (Brawl's disc alone, while Brawl is there).
 */
export const EventGameField = ({
  settings: s,
  put,
  run,
  disabled,
  testId,
}: {
  settings: EventSettings;
  put: (change: Partial<EventSettings>) => void;
  run: (what: () => Promise<void>) => Promise<unknown>;
  disabled: boolean;
  testId: string;
}) => {
  const { modsService } = useServices();
  const { games: main, coversUrl } = useMainGames();
  const mods = useModsState();
  const others = useMemo(() => otherGamesFor(mods?.builds ?? [], main), [mods, main]);
  const current = mainGameOf(s.pluginGame);
  const listed = main.some((g) => g.id === current.id);
  const own: ModBuild | undefined = s.game ? others.find((b) => b.hash === s.game!.build.hash) : undefined;
  const value = s.game ? (own ? OTHER + own.id : EVENTS_OWN) : MAIN + current.id;
  // A ruleset is one game's: another game starts without one.
  const pick = (picked: string) => {
    if (picked === value || picked === EVENTS_OWN) {
      return;
    }
    if (picked.startsWith(MAIN)) {
      put({ game: null, pluginGame: pluginGameId(picked.slice(MAIN.length)), ruleset: null });
      return;
    }
    void run(async () => {
      const game = await modsService.eventGame(picked.slice(OTHER.length));
      put({ game, pluginGame: "", ruleset: null });
    });
  };
  return (
    <TextField
      select={true}
      size="small"
      fullWidth={false}
      label={Messages.gameWord()}
      value={value}
      disabled={disabled}
      className={styles.nameField}
      data-testid={testId}
      onChange={(e) => pick(e.target.value)}
    >
      {!s.game && !listed && <MenuItem value={MAIN + current.id}>{current.name}</MenuItem>}
      {main.map((g) => (
        <MenuItem key={g.id} value={MAIN + g.id} data-testid={`event-game-pick-${g.id}`}>
          <span className={styles.gameChoice}>
            <GameArt item={g.item} coversUrl={coversUrl} size={22} />
            {g.name}
          </span>
        </MenuItem>
      ))}
      {(others.length > 0 || (s.game && !own)) && (
        <ListSubheader className={styles.gameChoiceHead}>{Messages.otherGames()}</ListSubheader>
      )}
      {s.game && !own && <MenuItem value={EVENTS_OWN}>{s.game.build.name}</MenuItem>}
      {others.map((b) => (
        <MenuItem key={b.id} value={OTHER + b.id}>
          {b.name}
        </MenuItem>
      ))}
    </TextField>
  );
};

/** Project+ is stored as no plugin game. */
const pluginGameId = (id: string) => (id === "pplus" ? "" : id);
