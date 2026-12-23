import type { LibrarySkin } from "@skins/types";
import { useCallback, useEffect, useMemo } from "react";

import { useLocalStorage } from "@/lib/hooks/use_local_storage";

import type { ArtPage } from "./use_picture_art";
import { missingArt, usePictureArt } from "./use_picture_art";

/**
 * The player's own pictures for their skins (use_picture_art.ts), with a switch, on at first, that makes the ones the
 * library's skins lack by itself: of every skin there is, then of each that comes. It does so once for a skin. One
 * whose art the player cancelled or reset, or the game could not make, is left to the button.
 */
export const useAutoArt = (skins: LibrarySkin[], page: Omit<ArtPage, "onTried">) => {
  const [auto, setAuto] = useLocalStorage("skins-auto-art", true);
  /** The skins it is done with (sha256). */
  const [tried, setTried] = useLocalStorage<string[]>("skins-auto-art-tried", []);

  const onTried = useCallback(
    (shas: string[]) => setTried((was) => [...was, ...shas.filter((sha) => !was.includes(sha))]),
    [setTried],
  );
  const { makeMissing, stopAuto, ...art } = usePictureArt({ ...page, onTried });
  const { making } = art;

  const next = useMemo(
    () => (auto ? skins.filter((s) => !making[s.sha256] && !tried.includes(s.sha256) && missingArt(s).length > 0) : []),
    [auto, skins, making, tried],
  );
  useEffect(() => {
    if (next.length > 0) {
      makeMissing(next, true);
    }
  }, [next, makeMissing]);

  /** (Removed, and brought in again later: it is a new one.) */
  useEffect(() => {
    if (skins.length > 0 && tried.some((sha) => !skins.some((s) => s.sha256 === sha))) {
      setTried(tried.filter((sha) => skins.some((s) => s.sha256 === sha)));
    }
  }, [skins, tried, setTried]);

  return {
    ...art,
    makeMissing,
    auto,
    setAuto: (on: boolean) => {
      setAuto(on);
      setTried([]);
      if (!on) {
        stopAuto();
      }
    },
  };
};

export type PictureArt = ReturnType<typeof useAutoArt>;
