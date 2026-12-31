import { characterStockKeys } from "@common/game_characters";
import CheckroomIcon from "@mui/icons-material/Checkroom";
import type { LibrarySkin, SkinPictures } from "@skins/types";
import { clsx } from "clsx";

import { useGameAssets } from "@/styles/game_theme";

import { Portrait } from "../portrait";
import styles from "./profiles.module.css";

type Props = {
  /** Those that are on in it, as many as there are. */
  skins: LibrarySkin[];
  pictures: Record<string, SkinPictures>;
  size: number;
};

/** How many of a profile's skins its cover shows. */
export const COVER = 4;

/** One skin of each fighter first, so a cover isn't four times the same one. */
export const coverOf = (skins: LibrarySkin[]): LibrarySkin[] => {
  const seen = new Set<number>();
  const first = skins.filter((s) => !seen.has(s.kind) && seen.add(s.kind));
  return [...first, ...skins.filter((s) => !first.includes(s))].slice(0, COVER);
};

/** A profile's picture: some of its skins. */
export const ProfileCover = ({ skins, pictures, size }: Props) => {
  const stocks = useGameAssets((s) => s.state?.manifest?.stocks);
  // (Without the disc's icons only skins with a picture of their own have something to show.)
  const seen = (s: LibrarySkin) =>
    pictures[s.sha256]?.csp?.own || pictures[s.sha256]?.bp?.own || stocks?.[characterStockKeys[s.kind] ?? ""];
  const shown = coverOf(skins.filter(seen));
  const several = shown.length === COVER;
  return (
    <span className={clsx(styles.cover, several && styles.coverFour)} style={{ width: size, height: size }}>
      {shown.length === 0 ? (
        <CheckroomIcon style={{ fontSize: size * 0.55 }} />
      ) : (
        (several ? shown : shown.slice(0, 1)).map((s) => (
          <span key={s.sha256}>
            <Portrait kind={s.kind} pictures={pictures[s.sha256]} size={several ? size / 2 - 3 : size - 10} />
          </span>
        ))
      )}
    </span>
  );
};
