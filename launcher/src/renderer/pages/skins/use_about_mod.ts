import type { AboutMod } from "@skins/types";
import { useEffect, useState } from "react";

/** What the site a mod is from says of it; null until it answers, offline, and for a mod from a file. */
export const useAboutMod = (modId: string | null): AboutMod | null => {
  const [about, setAbout] = useState<AboutMod | null>(null);
  useEffect(() => {
    let live = true;
    setAbout(null);
    if (modId) {
      window.launcher.skins
        .aboutMod(modId)
        .then((a) => live && setAbout(a))
        .catch(() => undefined);
    }
    return () => {
      live = false;
    };
  }, [modId]);
  return about;
};
