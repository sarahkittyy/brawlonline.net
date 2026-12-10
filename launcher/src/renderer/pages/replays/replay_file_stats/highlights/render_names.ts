// Rendered videos' file names (DESIGN.md §5: descriptive): the game's date and time from its
// replay's name, then who did what, e.g. "2026-10-20 1635 sarahkitty (Mr. Game & Watch) vs t3o7
// (Lucas)". The render queue makes them safe for the file system and unique.
import type { GameRef } from "@common/game_stages";
import type { HighlightPlayer, ReplayClip, ReplayHighlight, ReplayManualClip } from "@replays/highlights/types";

import { getGameCharacterName } from "@/lib/utils";

/** "2026-10-20 1635" from a replay file named the way ours are, else "". */
export function replayDateOf(filePath: string): string {
  const base = filePath.split(/[\\/]/).pop() ?? "";
  return /^(\d{4}-\d{2}-\d{2} \d{4})/.exec(base)?.[1] ?? "";
}

export function characterName(characterId: number, game?: GameRef): string {
  return getGameCharacterName(game, characterId) ?? "";
}

/**
 * The game's players as a highlight shows them: a Zelda or Sheik as the form they were in for most
 * of the string (ReplayHighlight.forms; bug report #323).
 */
export function highlightPlayers(
  players: Map<number, HighlightPlayer>,
  row: ReplayHighlight,
): Map<number, HighlightPlayer> {
  if (!row.forms?.length) {
    return players;
  }
  const shown = new Map(players);
  for (const { port, characterId } of row.forms) {
    const p = shown.get(port);
    if (p) {
      shown.set(port, { ...p, characterId });
    }
  }
  return shown;
}

function who(player: HighlightPlayer | undefined, game?: GameRef): string {
  if (!player) {
    return "";
  }
  const name = player.displayName || player.connectCode || `P${player.port}`;
  const character = characterName(player.characterId, game);
  return character ? `${name} (${character})` : name;
}

/** A highlight's, an L+R+Z clip's or a manual clip's video ("... Clip - sarahkitty (Snake) vs t3o7 (Lucas)"). */
export function clipVideoName(
  row: ReplayHighlight | ReplayClip | ReplayManualClip,
  players: Map<number, HighlightPlayer>,
  filePath: string,
  game?: GameRef,
): string {
  const date = replayDateOf(filePath);
  const shown = row.kind === "highlight" ? highlightPlayers(players, row) : players;
  const what =
    row.kind === "highlight"
      ? `${who(shown.get(row.attackerPort), game)} vs ${who(shown.get(row.victimPort), game)}`
      : row.kind === "manual"
      ? `Clip - ${[...players.values()].map((p) => who(p, game)).join(" vs ")}`
      : `Clip by ${who(players.get(row.port), game)}`;
  return [date, what].filter(Boolean).join(" ");
}

/** A combo movie of `count` highlights of one game. */
export function comboVideoName(players: HighlightPlayer[], count: number, filePath: string, game?: GameRef): string {
  const date = replayDateOf(filePath);
  const match = players.map((p) => who(p, game)).join(" vs ");
  return [date, match, `- combo movie (${count})`].filter(Boolean).join(" ");
}

/** A combo movie of `count` highlights from several games: named after when it was made. */
export function multiGameComboName(count: number, made: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${made.getFullYear()}-${pad(made.getMonth() + 1)}-${pad(made.getDate())} ${pad(made.getHours())}${pad(
    made.getMinutes(),
  )}`;
  return `${stamp} Combo movie (${count} highlights)`;
}
