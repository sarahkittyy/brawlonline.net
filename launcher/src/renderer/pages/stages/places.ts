import type { MusicArt } from "@music/types";
import type { BrawlBuild } from "@skins/types";
import type { StageArts, StageLayout, StageLibrary, StageSkin } from "@stages/types";
import { layoutsFor } from "@stages/types";

import { assetUrl } from "@/styles/game_theme";

import { pictureOf, stageSelectOf } from "../music/stages";
import { PPLUS } from "../skins/builds";

/** A stage of the stage select with its layouts. */
export type StagePlace = { id: number; name: string; icon: number | null; layouts: StageLayout[] };

/** The stages of a build in its stage select's order, then those it doesn't list. */
export const stagePlaces = (layouts: StageLayout[], build: string): StagePlace[] => {
  const by = new Map<number, StageLayout[]>();
  layouts.forEach((l) => by.set(l.stage, [...(by.get(l.stage) ?? []), l]));
  const places = stageSelectOf(build).flatMap((s): StagePlace[] => {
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

/** The picture of a stage of the player's: its mod's screenshot, else what was drawn of it or its mod's icon. */
export const stagePicture = (skin: StageSkin, icons: StageArts | null): string | undefined => {
  if (skin.picture) {
    return `url("${skin.picture}")`;
  }
  const all = icons?.of[skin.sha256]?.all;
  const files = all?.auto ?? all?.included;
  return icons && files ? `url("${assetUrl(`${icons.folder}/${files[0]}`)}")` : undefined;
};

/** What a build's own stages are called by. */
export const gameName = (builds: BrawlBuild[], build: string) =>
  [PPLUS, ...builds].find((b) => b.id === build)?.name ?? "";

/** A layout and the stage it is of. */
export type Where = { place: StagePlace; layout: StageLayout };

/** The buttons whose layouts have a picture of their own along the top of the stage's. */
const STRIPS = ["L", "R", "Z"];

/** What the stage select shows for a layout of the game's own, null where it has no picture for it. */
export const ownIcon = (art: MusicArt | null, { place, layout }: Where): { icon: string; wide?: string } | null => {
  const picture = (name: string) =>
    art?.names.includes(name) ? `url("${assetUrl(`${art.folder}/${name}.png`)}")` : undefined;
  if (layout.keys.includes("")) {
    const icon = picture(`${place.icon}_icon`);
    return icon ? { icon, wide: picture(`${place.icon}`) } : null;
  }
  const strip = layout.keys.filter((k) => STRIPS.includes(k)).flatMap((k) => picture(`${place.icon}_${k}`) ?? [])[0];
  return strip ? { icon: strip, wide: strip } : null;
};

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
