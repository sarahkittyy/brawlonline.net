import type { PictureKind, SkinPictures } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useRef, useState } from "react";

import type { PictureEdit } from "./picture_menu";
import { PictureMenu } from "./picture_menu";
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
  /** A skin has other pictures now. */
  const again = useCallback(
    (sha256: string) => {
      asked.current.delete(sha256);
      want([sha256]);
    },
    [want],
  );
  /** Shows what a reset of a skin's picture brings back, before it is done. */
  const showBefore = useCallback(
    (sha256: string, kind: PictureKind) =>
      setPictures((was) => {
        const of = was[sha256];
        return of ? { ...was, [sha256]: { ...of, [kind]: of[kind]?.before ?? null } } : was;
      }),
    [],
  );
  return { pictures, want, again, showBefore };
};

type RowProps = { pictures?: SkinPictures; large?: boolean; edit?: PictureEdit };

/**
 * What the game shows for a skin: its portrait on the character select screen, its battle portrait and its stock
 * icon. One the skin didn't come with is the default costume's, dimmed. With `edit`, each can be another.
 */
export const SkinPictureRow = ({ pictures, large, edit }: RowProps) => (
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
          {picture && edit && <PictureMenu kind={kind} picture={picture} edit={edit} />}
        </span>
      );
    })}
  </div>
);
