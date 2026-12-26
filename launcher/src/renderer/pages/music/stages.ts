import { gameStages } from "@common/game_stages";
import { ONLINE_GAMES } from "@common/online_games";
import type { MusicArt, MusicLayout, MusicState } from "@music/types";

import { assetUrl } from "@/styles/game_theme";

/** What has songs of its own on the page: a stage, the menus or the online waiting room. */
export type Place = { id: string; name: string; icon: number | null; layouts: MusicLayout[] };

export const MENU = "Menu";
/** The waiting room's list (crates/music card.rs, ROOM). */
export const ROOM = "Waiting_Room";

/** Not the menus or the waiting room: All leaves those as they are. */
export const isStage = (p: Place) => p.id !== MENU && p.id !== ROOM;

/**
 * The stage select's stages of a Brawl build (`BrawlBuild.id`), none when they aren't known. (A build is named by the
 * games catalog, its stages by mm's release of it: "cobalt-x", "cobalt-1.35.2".)
 */
export const stageSelectOf = (build: string) =>
  gameStages(ONLINE_GAMES.find((g) => g.catalogId === build)?.id ?? build);

const stagesOf = (state: MusicState): { id: number; name: string; icon: number | null }[] => {
  const known = stageSelectOf(state.build);
  return known.length > 0
    ? [...known]
    : state.stages.map((s) => ({ id: s.id, name: s.layouts[0].list.replace(/_/g, " "), icon: null }));
};

/** The build's stages in its stage select's order (as its lists are named, where that is not known), then the menus and the waiting room. */
export const placesOf = (state: MusicState, menu: string, room: string): Place[] => {
  const known = new Map(state.stages.map((s) => [s.id, s]));
  const places = stagesOf(state).flatMap((s): Place[] => {
    const layouts = (known.get(s.id)?.layouts ?? []).filter((l) => state.lists[l.list]);
    known.delete(s.id);
    return layouts.length > 0 ? [{ id: String(s.id), name: s.name, icon: s.icon, layouts }] : [];
  });
  for (const [id, name] of [
    [MENU, menu],
    [ROOM, room],
  ]) {
    if (state.lists[id]) {
      places.push({ id, name, icon: null, layouts: [{ keys: [""], list: id }] });
    }
  }
  return places;
};

/** The places where a song of the player's is, on or off. */
export const placesWith = (state: MusicState, places: Place[], id: string) =>
  places.filter((p) => p.layouts.some((l) => state.lists[l.list].rows.some((r) => r.song === id)));

/** Every list of `places`, once. */
export const listsOf = (places: Place[]): string[] => [...new Set(places.flatMap((p) => p.layouts.map((l) => l.list)))];

/** The place's picture, or that of the layout with `button`; undefined when the card has none. */
export const pictureOf = (art: MusicArt | null, place: Place, button?: string): string | undefined => {
  const name = button ? `${place.icon}_${button}` : String(place.icon);
  return place.icon !== null && art?.names.includes(name)
    ? `url("${assetUrl(`${art.folder}/${name}.png`)}")`
    : undefined;
};
