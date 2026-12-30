import type { RoomVisibility } from "@dolphin/hand_off_target";
import { ROOM_VISIBILITIES } from "@dolphin/hand_off_target";

import { useLocalStorage } from "@/lib/hooks/use_local_storage";

/** The kind of room Create room itself makes: the box ticked in its menu, kept on this computer. */
export const DEFAULT_VISIBILITY_KEY = "CREATE_ROOM_VISIBILITY";

/** A lobby of a machine game is public or private only (docs/design/brawl-mods.md). */
export const LOBBY_VISIBILITIES: readonly RoomVisibility[] = ["public", "private"];

/**
 * The default kind among the ones the picked game's rooms can be. One it can't be (friends only, a lobby) is private
 * there, never public.
 */
export function visibilityAmong(kept: string, kinds: readonly RoomVisibility[]): RoomVisibility {
  const known = ROOM_VISIBILITIES.find((v) => v === kept) ?? "public";
  return kinds.includes(known) ? known : "private";
}

export const useDefaultVisibility = () => useLocalStorage<string>(DEFAULT_VISIBILITY_KEY, "public");
