import type { BrawlBuild, LibrarySkin } from "@skins/types";
import { MAX_SKINS_ON } from "@skins/types";

/** Project+, where a skin is a costume of its own by default; in every other build it replaces one of the build's. */
export const PPLUS: BrawlBuild = { id: "pplus", name: "Project+" };

/** Whether the build has the skin's fighter: Brawl's Ivysaur is the Pokémon Trainer's, and it has no Roy. */
export const hasFighter = (build: BrawlBuild | undefined, skin: LibrarySkin) => !build?.without?.includes(skin.kind);

/** Whether a skin is on in the build. */
export const isOn = (skin: LibrarySkin, build: string) =>
  build === PPLUS.id ? skin.enabled : skin.replaces?.[build] !== undefined;

export const skinsOn = (skins: Iterable<LibrarySkin>, build: string) => [...skins].filter((s) => isOn(s, build)).length;

/** The fighter's skins that are extra costumes in Project+. */
export const extrasOf = (skins: Iterable<LibrarySkin>, kind: number) =>
  [...skins].filter((s) => s.kind === kind && s.enabled && s.replaces?.[PPLUS.id] === undefined);

/**
 * How many more skins like it the build has room for: in Project+ as extra costumes, elsewhere in the place of its own
 * that no skin has. `places`: how many costumes of the build each skin may replace. Undefined: not known.
 */
export const roomFor = (
  skin: LibrarySkin,
  skins: LibrarySkin[],
  build: string,
  places: Record<string, number>,
): number | undefined => {
  if (build === PPLUS.id) {
    return skin.room;
  }
  const of = places[skin.sha256];
  const taken = skins.filter((s) => s.fighter === skin.fighter && isOn(s, build)).length;
  return of === undefined ? undefined : Math.max(0, of - taken);
};

/**
 * The switch of several skins: on when as many of them are as there is room for (then it turns them off), and `full`
 * when none of those that are off fits.
 */
export const switchOf = (which: LibrarySkin[], build: string, room: (skin: LibrarySkin) => number | undefined) => {
  const off = which.filter((s) => !isOn(s, build));
  const full = off.every((s) => room(s) === 0);
  return { on: full && off.length < which.length, full };
};

/**
 * Whether the skins `which` can be turned on in the build: "no" past what the game can have, or when their fighters have
 * no room for them all in Project+; "replace" when there is no room but the one skin can take a costume's place.
 */
export const turnOn = (which: LibrarySkin[], skins: Iterable<LibrarySkin>, build: string): "yes" | "replace" | "no" => {
  const off = which.filter((s) => !isOn(s, build));
  if (off.length > MAX_SKINS_ON - skinsOn(skins, build)) {
    return "no";
  }
  const fits = (s: LibrarySkin) => s.room === undefined || off.filter((o) => o.kind === s.kind).length <= s.room;
  if (build !== PPLUS.id || off.every(fits)) {
    return "yes";
  }
  return off.length === 1 ? "replace" : "no";
};
