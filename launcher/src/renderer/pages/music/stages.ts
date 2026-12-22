import { gameStages } from "@common/game_stages";
import type { MusicArt, MusicLayout, MusicState } from "@music/types";

import { assetUrl } from "@/styles/game_theme";

/** What has songs of its own on the page: a stage, or the menus (no id). */
export type Place = { id: string; name: string; icon: number | null; layouts: MusicLayout[] };

export const MENU = "Menu";

/** The build's stages in its stage select's order, then the menus. */
export const placesOf = (state: MusicState, menu: string): Place[] => {
  const known = new Map(state.stages.map((s) => [s.id, s]));
  const places = gameStages(state.build).flatMap((s): Place[] => {
    const layouts = (known.get(s.id)?.layouts ?? []).filter((l) => state.lists[l.list]);
    known.delete(s.id);
    return layouts.length > 0 ? [{ id: String(s.id), name: s.name, icon: s.icon, layouts }] : [];
  });
  if (state.lists[MENU]) {
    places.push({ id: MENU, name: menu, icon: null, layouts: [{ keys: [""], list: MENU }] });
  }
  return places;
};

/** The place's picture, or that of the layout with `button`; undefined when the card has none. */
export const pictureOf = (art: MusicArt | null, place: Place, button?: string): string | undefined => {
  const name = button ? `${place.icon}_${button}` : String(place.icon);
  return place.icon !== null && art?.names.includes(name)
    ? `url("${assetUrl(`${art.folder}/${name}.png`)}")`
    : undefined;
};
