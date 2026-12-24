import { gameStages } from "@common/game_stages";
import type { MusicArt } from "@music/types";
import type { StageLayout, StageLibrary, StageSkin } from "@stages/types";
import { layoutsFor } from "@stages/types";

import { pictureOf } from "../music/stages";

/** A stage of the stage select with its layouts. */
export type StagePlace = { id: number; name: string; icon: number | null; layouts: StageLayout[] };

/** The stages in the stage select's order, then those it doesn't list. */
export const stagePlaces = (layouts: StageLayout[]): StagePlace[] => {
  const by = new Map<number, StageLayout[]>();
  layouts.forEach((l) => by.set(l.stage, [...(by.get(l.stage) ?? []), l]));
  const places = gameStages("pplus").flatMap((s): StagePlace[] => {
    const of = by.get(s.id);
    by.delete(s.id);
    return of ? [{ id: s.id, name: s.name, icon: s.icon, layouts: of }] : [];
  });
  for (const [id, of] of by) {
    places.push({ id, name: of[0].id.replaceAll("_", " "), icon: null, layouts: of });
  }
  return places;
};

export const buttonOf = (layout: StageLayout) => layout.keys.find((k) => k !== "");

export const placePicture = (art: MusicArt | null, place: StagePlace, layout?: StageLayout) => {
  const of = { id: String(place.id), name: place.name, icon: place.icon, layouts: [] };
  return (layout && pictureOf(art, of, buttonOf(layout))) ?? pictureOf(art, of);
};

/** A layout and the stage it is of. */
export type Where = { place: StagePlace; layout: StageLayout };

export const whereIs = (places: StagePlace[], id: string): Where | null => {
  for (const place of places) {
    const layout = place.layouts.find((l) => l.id === id);
    if (layout) {
      return { place, layout };
    }
  }
  return null;
};

/** The player's stages that can be on `layout`, those that play online there first. */
export const skinsFor = (library: StageLibrary, layout: string): StageSkin[] =>
  library.skins
    .filter((s) => layoutsFor(s).includes(layout))
    .sort((a, b) => Number(a.checks.offline === layout) - Number(b.checks.offline === layout) || a.addedAt - b.addedAt);

/** The layouts a stage is on. */
export const onOf = (library: StageLibrary, sha256: string) =>
  Object.keys(library.on).filter((layout) => library.on[layout] === sha256);
