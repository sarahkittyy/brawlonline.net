import type { LibrarySkin, ReplaceSlot } from "@skins/types";
import { useEffect, useState } from "react";

import { PPLUS } from "./builds";

/** The fighter's costumes in Project+, for the skin `sha256`; null until they are read. */
export const usePplusSlots = (sha256: string): ReplaceSlot[] | null => {
  const [slots, setSlots] = useState<ReplaceSlot[] | null>(null);
  useEffect(() => {
    let live = true;
    window.launcher.skins
      .replaceSlots(sha256, PPLUS.id)
      .then((s) => live && setSlots(s))
      .catch(() => live && setSlots([]));
    return () => {
      live = false;
    };
  }, [sha256]);
  return slots;
};

export type Costume = { css: number; portrait?: string; others: boolean };

/** Each costume of the character select screen (some share a file), in its order. */
export const costumesOf = (slots: ReplaceSlot[]): Costume[] =>
  slots
    .flatMap(({ css = [], portraits = [], others = false }) =>
      css.map((n, i) => ({ css: n, portrait: portraits[i], others })),
    )
    .sort((a, b) => a.css - b.css);

/** The costume the other players see the skin as. */
export const othersSee = (skin: LibrarySkin, slots: ReplaceSlot[]): Partial<Costume> => {
  const no = skin.enabled ? skin.replaces?.[PPLUS.id] : undefined;
  const css = skin.fallback ?? slots.find((s) => s.no === no)?.css?.[0] ?? skin.baseSlot;
  return costumesOf(slots).find((c) => c.css === css) ?? { css };
};
