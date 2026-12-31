import type { MusicState } from "@music/types";
import { useEffect, useState } from "react";

import { PPLUS } from "../skins/builds";
import type { SkinsTab } from "../skins/skins_store";

/** The player's songs that play somewhere. */
const songsOn = (state: MusicState) => {
  const rows = state.customOff ? [] : Object.values(state.lists).flatMap((l) => l.rows);
  const own = rows.filter((r) => r.on && !r.silent).map((r) => r.song ?? (r.key.startsWith("c:") ? r.key : null));
  return new Set(own.filter(Boolean).map((id) => id!.replace(/^c:/, ""))).size;
};

/** How much of Project+'s customization is on, by its tab of the Skins page; one that can't be read is left out. */
export const useCustomization = () => {
  const [counts, setCounts] = useState<Partial<Record<SkinsTab, number>>>({});
  useEffect(() => {
    let gone = false;
    const tell = (tab: SkinsTab, count: Promise<number>) =>
      void count.then(
        (n) => !gone && setCounts((was) => ({ ...was, [tab]: n })),
        () => undefined,
      );
    const { skins, stages, music } = window.launcher;
    tell(
      "characters",
      skins.library().then((l) => l.skins.filter((s) => s.enabled).length),
    );
    tell(
      "stages",
      stages.library(PPLUS.id).then((l) => new Set(Object.values(l.on)).size),
    );
    tell("music", music.state(PPLUS.id).then(songsOn));
    return () => {
      gone = true;
    };
  }, []);
  return counts;
};
