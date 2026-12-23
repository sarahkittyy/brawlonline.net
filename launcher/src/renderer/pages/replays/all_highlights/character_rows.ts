// The Highlights page's fighter filter: whose a row is.
import { isCharacter } from "@common/game_characters";
import { gameOfBuild } from "@common/game_stages";

import type { HighlightEntry } from "@/pages/replays/replay_file_stats/highlights/highlight_list";

/**
 * The characters a row is of (each with the game it was played in): a highlight's attacker (the form they were in), a
 * hotkey clip's player, anyone in a manual clip.
 */
const charactersOf = ({ row, game }: HighlightEntry): number[] => {
  const port = row.kind === "highlight" ? row.attackerPort : row.kind === "manual" ? null : row.port;
  const form = row.kind === "highlight" ? row.forms?.find((f) => f.port === port) : undefined;
  return form
    ? [form.characterId]
    : game.players.filter((p) => port === null || p.port === port).map((p) => p.characterId);
};

/** Whether the row is of the character (Project+'s kind of it), or a mod's form of it. */
export const isOfCharacter = (e: HighlightEntry, character: number): boolean => {
  const build = gameOfBuild(e.game.gameBuild);
  return charactersOf(e).some((kind) => isCharacter(build, kind, character));
};
