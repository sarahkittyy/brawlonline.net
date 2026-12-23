import type { BrawlBuild, LibrarySkin } from "@skins/types";
import { MAX_SKINS_ON } from "@skins/types";

/** Project+, where a skin is a costume of its own; in every other build it replaces one of the build's. */
export const PPLUS: BrawlBuild = { id: "pplus", name: "Project+" };

/** Whether a skin is on in the build. */
export const isOn = (skin: LibrarySkin, build: string) =>
  build === PPLUS.id ? skin.enabled : skin.replaces?.[build] !== undefined;

export const skinsOn = (skins: Iterable<LibrarySkin>, build: string) => [...skins].filter((s) => isOn(s, build)).length;

/** How many more skins can be on in the build. */
export const skinRoom = (skins: Iterable<LibrarySkin>, build: string) => MAX_SKINS_ON - skinsOn(skins, build);
