import type { SkinPictures } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useRef, useState } from "react";

import styles from "./skins_page.module.css";

const KINDS = ["csp", "bp", "stc"] as const;

/** Skins' pictures, asked for as they come into view (of the library, or of the mod looked at `looked`). */
export const useSkinPictures = (looked?: string) => {
  const [pictures, setPictures] = useState<Record<string, SkinPictures>>({});
  const asked = useRef(new Set<string>());
  const want = useCallback(
    (shas: string[]) => {
      const fresh = shas.filter((s) => !asked.current.has(s));
      if (fresh.length === 0) {
        return;
      }
      fresh.forEach((s) => asked.current.add(s));
      window.launcher.skins
        .skinPictures(fresh, looked)
        .then((got) => setPictures((was) => ({ ...was, ...got })))
        .catch(() => fresh.forEach((s) => asked.current.delete(s)));
    },
    [looked],
  );
  return { pictures, want };
};

/**
 * What the game shows for a skin: its portrait on the character select screen, its battle portrait and its stock
 * icon. One the skin didn't come with is the default costume's, dimmed.
 */
export const SkinPictureRow = ({ pictures, large }: { pictures?: SkinPictures; large?: boolean }) => (
  <div className={clsx(styles.pictures, large && styles.large)} data-testid="skin-pictures">
    {KINDS.map((kind) => {
      const picture = pictures?.[kind];
      return (
        <span key={kind} className={clsx(styles.picture, styles[kind])}>
          {picture && (
            <img
              src={picture.url}
              alt=""
              draggable={false}
              className={clsx(!picture.own && styles.default)}
              data-testid={`skin-${kind}-${picture.own ? "own" : "default"}`}
            />
          )}
        </span>
      );
    })}
  </div>
);
