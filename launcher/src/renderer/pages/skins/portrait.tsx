import type { SkinPictures } from "@skins/types";

import { FighterIcon } from "./fighter";
import styles from "./skins_page.module.css";

type Props = { kind: number; pictures?: SkinPictures; size: number };

/** In the place of a skin's render when the game can't make one: its own portrait, or else its fighter's icon. */
export const Portrait = ({ kind, pictures, size }: Props) => {
  const own = [pictures?.csp, pictures?.bp].find((p) => p?.own);
  return own ? (
    <img src={own.url} alt="" draggable={false} className={styles.portrait} />
  ) : (
    <FighterIcon kind={kind} size={size} />
  );
};
