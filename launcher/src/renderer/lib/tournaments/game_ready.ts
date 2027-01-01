import type { EventSettings } from "@accounts/tournament_types";
import { PPLUS_ONLINE_GAME } from "@common/online_games";
import { IsoValidity } from "@common/types";

import { emissaryNeedsSetUp, useEmissary } from "@/lib/emissary/use_emissary";
import { useHomeGames } from "@/lib/home_games/use_home_games";
import { useIsoVerification } from "@/lib/hooks/use_iso_verification";
import { useSettings } from "@/lib/hooks/use_settings";
import { useChipDownloads } from "@/pages/play/game_chips/game_chips";
import type { ChipDownload } from "@/pages/play/game_chips/game_chips_view";

import { eventGameName, mainGameItem, mainGameOf } from "./event_games";
import { eventStanding, useEventStanding } from "./other_games";

/** What keeps the player from playing an event here, in the order Play would stop on it. */
export type GameNeed =
  /** No disc image chosen, or one that is not Brawl's. */
  | { kind: "disc"; chosen: boolean }
  /** A main game that is not on this computer (or not whole, or an older release). */
  | { kind: "download"; name: string; catalogId: string; download: ChipDownload }
  /** Project+ is played with EmissaryRecomp, which is not set up. */
  | { kind: "emissary" }
  /** An Other Games event: none of the player's games is on its disc. */
  | { kind: "other"; name: string; hash: string };

/**
 * What is missing for the player to play an event: known when they enter and check in, not when their set is called and
 * its clock runs. The checks are Play's own (use_play.ts), and Other Games' for an event of one.
 */
export function useGameNeed(settings: Pick<EventSettings, "game" | "pluginGame">): GameNeed | null {
  const home = useHomeGames();
  const downloads = useChipDownloads(home.library.items);
  const isoPath = useSettings((s) => s.settings.isoPath);
  const playWith = useSettings((s) => s.settings.playProjectPlusWith);
  const validity = useIsoVerification((s) => s.validity);
  const emissary = useEmissary((s) => s.state);
  const other = settings.game ?? null;
  const { mods, checked } = useEventStanding(other);
  if (other) {
    const standing = eventStanding(other, mods, checked);
    return standing && !standing.joinable
      ? { kind: "other", name: other.build.name, hash: other.build.hash.slice(0, 8) }
      : null;
  }
  if (!isoPath) {
    return { kind: "disc", chosen: false };
  }
  if (validity === IsoValidity.INVALID) {
    return { kind: "disc", chosen: true };
  }
  const game = mainGameOf(settings.pluginGame);
  if (game.id === PPLUS_ONLINE_GAME) {
    return playWith === "emissary" && emissaryNeedsSetUp(emissary) ? { kind: "emissary" } : null;
  }
  const item = mainGameItem(home, game.id);
  const download = item && downloads[item.key];
  const catalogId = item?.entry?.game.id;
  return download && catalogId ? { kind: "download", name: eventGameName(settings, home), catalogId, download } : null;
}
