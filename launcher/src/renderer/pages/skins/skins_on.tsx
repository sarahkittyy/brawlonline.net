import CheckroomIcon from "@mui/icons-material/Checkroom";
import type { BrawlBuild, LibrarySkin } from "@skins/types";
import { MAX_SKINS_ON } from "@skins/types";

import { skinsOn } from "./builds";
import styles from "./skins_page.module.css";

type Props = { skins: LibrarySkin[]; build: BrawlBuild };

/** How many of the skins a game can have are on in it. */
export const SkinsOn = ({ skins, build }: Props) => {
  const on = skinsOn(skins, build.id);
  return (
    <div className={styles.skinsOn} data-full={on >= MAX_SKINS_ON || undefined} data-testid="skins-on">
      <CheckroomIcon />
      <span className={styles.skinsOnGame}>{build.name}</span>
      <div
        className={styles.skinsOnBar}
        role="meter"
        aria-label={build.name}
        aria-valuemin={0}
        aria-valuemax={MAX_SKINS_ON}
        aria-valuenow={on}
      >
        <div style={{ width: `${Math.min(100, (on / MAX_SKINS_ON) * 100)}%` }} />
      </div>
      <span className={styles.skinsOnCount}>
        {on} / {MAX_SKINS_ON}
      </span>
    </div>
  );
};
